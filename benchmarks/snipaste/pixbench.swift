// pixbench: drives a screenshot app through its real shortcuts and samples it from outside.
//
// One process, two roles: the main thread shows a fixed picture (the "fixture"), a worker
// thread posts HID events, watches the window server, the screen's frames, the pasteboard and
// the target's kernel counters, and writes one JSON object per line.
//
//   swiftc -O pixbench.swift -o pixbench && ./pixbench --help

import AppKit
import CoreMedia
import Darwin
import IOKit
import ScreenCaptureKit

// MARK: - Clock and output

var timebase = mach_timebase_info_data_t()
func ms(ofMach t: UInt64) -> Double { Double(t) * Double(timebase.numer) / Double(timebase.denom) / 1e6 }
func now() -> Double { ms(ofMach: mach_absolute_time()) }
func pause(_ milliseconds: Double) { usleep(UInt32(max(0, milliseconds) * 1000)) }

var output = FileHandle.standardOutput
func emit(_ record: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: record, options: [.sortedKeys])
    output.write(data + Data("\n".utf8))
}
func note(_ s: String) { FileHandle.standardError.write(Data((s + "\n").utf8)) }

// MARK: - Targets

struct Target {
    let name, bundle, path: String
    let hotkey: CGKeyCode
    /// Started as a child of this program instead of through LaunchServices: it has this
    /// program's permissions, and an installed copy that the user runs stays as it is.
    var binary: String? = nil
    let config: (URL) throws -> Void
}

/// The settings both versions of Pixpaste run with.
func pixpasteConfig(_ home: URL) -> [String: Any] {
    ["version": 1, "capture_shortcut": "cmd+2", "image_format": "png", "save_behavior": "quick_save",
     "save_directory": home.appendingPathComponent("shots").path, "auto_check_updates": false]
}
let repository = URL(fileURLWithPath: #filePath).standardizedFileURL.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().path

func writePixpasteConfig(_ home: URL) throws {
    let dir = home.appendingPathComponent("Library/Application Support/io.pixpaste.app")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let raw = String(data: try JSONSerialization.data(withJSONObject: pixpasteConfig(home)), encoding: .utf8)!
    let line = try JSONSerialization.data(withJSONObject: ["set", "pixpaste.config.v1", raw])
    try (line + Data("\n".utf8)).write(to: dir.appendingPathComponent("storage.log"))
}

/// Both apps read their settings below `HOME`, so a run gets a home of its own and never
/// touches the user's settings, history or saved files.
let targets: [String: Target] = [
    "pixpaste": Target(
        name: "pixpaste", bundle: "io.pixpaste.app", path: "/Applications/Pixpaste.app", hotkey: 19,
        config: writePixpasteConfig),
    // The installed release again, and its rewrite in Blood, side by side with the user's own.
    "rust": Target(
        name: "rust", bundle: "io.pixpaste.app", path: "/Applications/Pixpaste.app", hotkey: 19,
        binary: "/Applications/Pixpaste.app/Contents/MacOS/Pixpaste", config: writePixpasteConfig),
    // What `nsh package` built last, or another binary to try.
    "built": Target(
        name: "built", bundle: "io.pixpaste.app", path: repository + "/.nsh/out/Pixpaste.app", hotkey: 19,
        binary: ProcessInfo.processInfo.environment["PIXPASTE_BINARY"]
            ?? repository + "/.nsh/out/Pixpaste.app/Contents/MacOS/Pixpaste",
        config: writePixpasteConfig),
    "blood": Target(
        name: "blood", bundle: "io.pixpaste.blood", path: repository + "/blood/build/Pixpaste Blood.app", hotkey: 19,
        binary: repository + "/blood/build/Pixpaste Blood.app/Contents/MacOS/PixpasteBlood",
        config: { home in
            let dir = home.appendingPathComponent("Library/Application Support/io.pixpaste.blood")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try JSONSerialization.data(withJSONObject: pixpasteConfig(home)).write(to: dir.appendingPathComponent("config.json"))
        }),
    "snipaste": Target(
        name: "snipaste", bundle: "com.Snipaste", path: "/Applications/Snipaste.app", hotkey: 18,
        config: { home in
            let dir = home.appendingPathComponent(".snipaste")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let shots = home.appendingPathComponent("shots").path
            try """
            [General]
            first_run=false
            language=zh_cn
            start_on_boot=false

            [Hotkey]
            snip="67108913, 67108882"

            [Output]
            quick_save_path=\(shots)/Snipaste_$yyyy-MM-dd_HH-mm-ss$.png
            """.write(to: dir.appendingPathComponent("config.ini"), atomically: true, encoding: .utf8)
        }),
]

// MARK: - Kernel counters

func rusage(_ pid: pid_t) -> rusage_info_v6? {
    var info = rusage_info_v6()
    let ok = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) }
    }
    return ok == 0 ? info : nil
}

func threads(_ pid: pid_t) -> Int {
    var info = proc_taskinfo()
    let size = Int32(MemoryLayout<proc_taskinfo>.size)
    return proc_pidinfo(pid, PROC_PIDTASKINFO, 0, &info, size) == size ? Int(info.pti_threadnum) : -1
}

func openFiles(_ pid: pid_t) -> Int {
    let bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, nil, 0)
    guard bytes > 0 else { return -1 }
    var list = [proc_fdinfo](repeating: proc_fdinfo(), count: Int(bytes) / MemoryLayout<proc_fdinfo>.stride)
    let got = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, &list, bytes)
    return Int(got) / MemoryLayout<proc_fdinfo>.stride
}

/// GPU time the driver books to the process, in ms, since it opened its device.
func gpuMs(_ pid: pid_t) -> Double {
    var iterator: io_iterator_t = 0
    guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOAccelerator"), &iterator) == 0 else { return -1 }
    defer { IOObjectRelease(iterator) }
    var total = 0.0
    while case let service = IOIteratorNext(iterator), service != 0 {
        defer { IOObjectRelease(service) }
        var children: io_iterator_t = 0
        guard IORegistryEntryGetChildIterator(service, kIOServicePlane, &children) == 0 else { continue }
        defer { IOObjectRelease(children) }
        while case let child = IOIteratorNext(children), child != 0 {
            defer { IOObjectRelease(child) }
            func property(_ key: String) -> Any? {
                IORegistryEntryCreateCFProperty(child, key as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue()
            }
            guard let owner = property("IOUserClientCreator") as? String, owner.hasPrefix("pid \(pid),"),
                  let usage = property("AppUsage") as? [[String: Any]] else { continue }
            for u in usage { total += ((u["accumulatedGPUTime"] as? NSNumber)?.doubleValue ?? 0) / 1e6 }
        }
    }
    return total
}

func pid(named name: String) -> pid_t? {
    var pids = [pid_t](repeating: 0, count: 8192)
    let n = proc_listallpids(&pids, Int32(MemoryLayout<pid_t>.size * pids.count))
    for p in pids.prefix(Int(max(0, n))) where p > 0 {
        var buffer = [CChar](repeating: 0, count: 256)
        proc_name(p, &buffer, 256)
        if String(cString: buffer) == name, rusage(p) != nil { return p }
    }
    return nil
}

func counters(_ pid: pid_t) -> [String: Any] {
    guard let r = rusage(pid) else { return [:] }
    return [
        "footprint_mb": Double(r.ri_phys_footprint) / 1048576, "rss_mb": Double(r.ri_resident_size) / 1048576,
        "footprint_peak_mb": Double(r.ri_lifetime_max_phys_footprint) / 1048576,
        "cpu_ms": ms(ofMach: r.ri_user_time + r.ri_system_time),
        "wakeups_idle": r.ri_pkg_idle_wkups, "wakeups_interrupt": r.ri_interrupt_wkups,
        "disk_read_mb": Double(r.ri_diskio_bytesread) / 1048576,
        "disk_write_mb": Double(r.ri_diskio_byteswritten) / 1048576,
        "energy_mj": Double(r.ri_energy_nj) / 1e6, "instructions_m": Double(r.ri_instructions) / 1e6,
        "gpu_ms": gpuMs(pid), "threads": threads(pid), "fds": openFiles(pid),
    ]
}

/// Footprint and CPU time of a process over time.
final class Sampler {
    private let pid: pid_t
    private let every: Double
    private var running = true
    private let done = DispatchSemaphore(value: 0)
    private(set) var rows: [[Double]] = []
    init(_ pid: pid_t, every: Double = 5) {
        self.pid = pid
        self.every = every
        rows.reserveCapacity(4096)
        let thread = Thread { [self] in
            while running {
                if let r = rusage(pid) {
                    rows.append([now(), Double(r.ri_phys_footprint) / 1048576, ms(ofMach: r.ri_user_time + r.ri_system_time)])
                }
                pause(every)
            }
            done.signal()
        }
        thread.qualityOfService = .userInteractive
        thread.start()
    }
    func stop() -> [[Double]] {
        running = false
        done.wait()
        return rows
    }
}

// MARK: - Windows

struct Win { let id: Int; let layer: Int; let frame: CGRect }
func windows(of pid: pid_t) -> [Win] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.compactMap { w in
        guard (w["kCGWindowOwnerPID"] as? pid_t) == pid,
              let frame = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary) else { return nil }
        return Win(id: w["kCGWindowNumber"] as! Int, layer: w["kCGWindowLayer"] as! Int, frame: frame)
    }
}
let screen = CGDisplayBounds(CGMainDisplayID())
func overlay(of pid: pid_t) -> Win? {
    windows(of: pid).first { $0.layer > 24 && $0.frame.width >= screen.width - 2 && $0.frame.height >= screen.height - 2 }
}
/// Snipaste's pins are on the menu bar's layer; the menu bar item itself is lower than 60 points.
func pins(of pid: pid_t) -> [Win] { windows(of: pid).filter { $0.layer <= 25 && $0.frame.height > 60 && $0.frame.height < 900 } }

/// When `condition` first holds, looking every `every` ms; nil after `timeout`.
func wait(_ timeout: Double, every: Double = 0.5, _ condition: () -> Bool) -> Double? {
    let end = now() + timeout
    while now() < end {
        if condition() { return now() }
        pause(every)
    }
    return nil
}

// MARK: - Input, and staying out of the user's way

let mine: Int64 = 0x7069_7862
let source = CGEventSource(stateID: .hidSystemState)
/// Starts as "just now", so that a run never begins under the user's hands.
var lastHuman = 0.0

func post(_ event: CGEvent?) {
    guard let event else { return }
    event.setIntegerValueField(.eventSourceUserData, value: mine)
    event.post(tap: .cghidEventTap)
}
/// Returns when the key went down.
@discardableResult func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) -> Double {
    let down = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true)
    down?.flags = flags
    let up = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false)
    up?.flags = flags
    let at = now()
    post(down)
    pause(12)
    post(up)
    return at
}
@discardableResult func mouse(_ type: CGEventType, _ at: CGPoint, clicks: Int64 = 1) -> Double {
    let e = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: at, mouseButton: .left)
    e?.setIntegerValueField(.mouseEventClickState, value: type == .mouseMoved ? 0 : clicks)
    let t = now()
    post(e)
    return t
}
func click(_ at: CGPoint) {
    mouse(.leftMouseDown, at)
    pause(25)
    mouse(.leftMouseUp, at)
}
func drag(from a: CGPoint, to b: CGPoint, steps: Int = 16, stepMs: Double = 8) {
    mouse(.mouseMoved, a)
    pause(30)
    mouse(.leftMouseDown, a)
    pause(16)
    for i in 1...steps {
        let k = CGFloat(i) / CGFloat(steps)
        mouse(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k))
        pause(stepMs)
    }
    pause(16)
    mouse(.leftMouseUp, b)
}

/// Notes every hardware event that this program did not post.
func watchHuman() {
    let types: [CGEventType] = [.mouseMoved, .leftMouseDown, .rightMouseDown, .leftMouseDragged, .keyDown, .flagsChanged, .scrollWheel]
    let mask = types.reduce(CGEventMask(0)) { $0 | (1 << $1.rawValue) }
    let tap = CGEvent.tapCreate(
        tap: .cgSessionEventTap, place: .headInsertEventTap, options: .listenOnly, eventsOfInterest: mask,
        callback: { _, type, event, _ in
            if event.getIntegerValueField(.eventSourceUserData) != mine, type.rawValue < 64 { lastHuman = now() }
            return Unmanaged.passUnretained(event)
        }, userInfo: nil)
    guard let tap else { note("no event tap: the user's input cannot be told apart"); exit(2) }
    let loop = CFMachPortCreateRunLoopSource(nil, tap, 0)
    CFRunLoopAddSource(CFRunLoopGetMain(), loop, .commonModes)
}

/// Waits until the user has left the machine alone for 20 s, with the fixture out of the way.
func waitForQuiet() {
    guard now() - lastHuman < 20000 else { return }
    note("paused: the machine is in use")
    DispatchQueue.main.sync { NSApp.hide(nil) }
    while now() - lastHuman < 20000 { pause(500) }
    DispatchQueue.main.sync { NSApp.unhide(nil) }
    focusFixture()
    pause(500)
}

// MARK: - Fixture

/// A picture that is the same on every run: text-like rows, cards and a noisy photo.
final class Picture: NSView {
    let seed: UInt64
    init(seed: UInt64, frame: NSRect) { self.seed = seed; super.init(frame: frame) }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override func draw(_ dirty: NSRect) {
        var state = seed
        func random() -> CGFloat {
            state ^= state << 13; state ^= state >> 7; state ^= state << 17
            return CGFloat(state % 10_000) / 10_000
        }
        NSColor(srgbRed: 0.93, green: 0.94, blue: 0.96, alpha: 1).setFill()
        bounds.fill()
        var y: CGFloat = 24
        while y < bounds.height - 20 {
            var x: CGFloat = 24
            while x < bounds.width * 0.55 {
                let w = 12 + random() * 60
                NSColor(srgbRed: 0.15, green: 0.18, blue: 0.25, alpha: 1).setFill()
                NSRect(x: x, y: y, width: w, height: 8).fill()
                x += w + 7
            }
            y += 20
        }
        let photo = NSRect(x: bounds.width * 0.6, y: 24, width: bounds.width * 0.36, height: bounds.height - 48)
        var py = photo.minY
        while py < photo.maxY {
            var px = photo.minX
            while px < photo.maxX {
                NSColor(srgbRed: 0.2 + 0.6 * (px - photo.minX) / photo.width + 0.1 * random(),
                        green: 0.3 + 0.5 * (py - photo.minY) / photo.height + 0.1 * random(),
                        blue: 0.5 + 0.2 * random(), alpha: 1).setFill()
                NSRect(x: px, y: py, width: 2, height: 2).fill()
                px += 2
            }
            py += 2
        }
    }
}

final class FixtureWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to _: NSScreen?) -> NSRect { r }
    /// When a shortcut nobody had taken arrived here.
    static var leaked: [Double] = []
    override func performKeyEquivalent(with event: NSEvent) -> Bool { FixtureWindow.leaked.append(now()); return true }
    override func keyDown(with event: NSEvent) { FixtureWindow.leaked.append(now()) }
}

/// In global points, y down.
let cardA = CGRect(x: 160, y: 180, width: 460, height: 340)
let cardB = CGRect(x: 820, y: 420, width: 460, height: 340)
var fixture: [FixtureWindow] = []
func showFixture() {
    for (i, r) in [screen, cardA, cardB].enumerated() {
        let flipped = NSRect(x: r.minX, y: screen.height - r.maxY, width: r.width, height: r.height)
        let w = FixtureWindow(contentRect: flipped, styleMask: .borderless, backing: .buffered, defer: false)
        let picture = Picture(seed: UInt64(77 + i * 1000), frame: NSRect(origin: .zero, size: r.size))
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(r.width) * 2, pixelsHigh: Int(r.height) * 2, bitsPerSample: 8,
                                      samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            .retagging(with: .sRGB)!
        bitmap.size = r.size
        picture.cacheDisplay(in: picture.bounds, to: bitmap)
        let view = NSView(frame: picture.frame)
        view.wantsLayer = true
        view.layer!.contents = bitmap.cgImage
        w.contentView = view
        w.hasShadow = false
        w.isReleasedWhenClosed = false
        w.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        fixture.append(w)
        w.orderFrontRegardless()
    }
    NSApp.activate(ignoringOtherApps: true)
    fixture.last!.makeKey()
}
/// Brings the fixture in front of every normal window and makes sure that it got there.
func focusFixture() {
    for _ in 0..<20 {
        DispatchQueue.main.sync {
            NSApp.activate(ignoringOtherApps: true)
            fixture.forEach { $0.orderFrontRegardless() }
            fixture.last!.makeKey()
        }
        pause(20)
        // Card B, card A, then the page they lie on.
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        let front = list.filter { ($0["kCGWindowLayer"] as? Int) == 0 }.prefix(3)
        if front.map({ $0["kCGWindowNumber"] as? Int }) == fixture.reversed().map({ $0.windowNumber }) { return }
        pause(80)
    }
    note("the fixture is not in front")
    exit(3)
}

// MARK: - The screen's frames

/// What the display showed, by the time each frame went on screen.
final class Eye: NSObject, SCStreamOutput {
    static let width = 490, height = 318
    struct Frame { let at: Double; let changed: Double; let step: Double; let probes: [Double] }
    private var stream: SCStream?
    private let queue = DispatchQueue(label: "eye", qos: .userInteractive)
    private var reference: [UInt8] = [], last: [UInt8] = []
    private var frames: [Frame] = []
    /// Points of the screen whose brightness each frame records.
    var probes: [CGPoint] = []

    /// Records nothing unless `PIXBENCH_RECORD=1`: with a screen stream running, macOS 27.4's
    /// window server once hung and ended the user's session. Without it there are no frame times.
    func start() throws {
        guard ProcessInfo.processInfo.environment["PIXBENCH_RECORD"] == "1" else { return }
        var failure: Error?
        let ready = DispatchSemaphore(value: 0)
        Task {
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
                let filter = SCContentFilter(display: content.displays[0], excludingWindows: [])
                let config = SCStreamConfiguration()
                config.width = Eye.width
                config.height = Eye.height
                config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
                config.queueDepth = 8
                config.showsCursor = false
                config.pixelFormat = kCVPixelFormatType_32BGRA
                let s = SCStream(filter: filter, configuration: config, delegate: nil)
                try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
                try await s.startCapture()
                stream = s
            } catch { failure = error }
            ready.signal()
        }
        ready.wait()
        if let failure { throw failure }
    }
    func stop() {
        let done = DispatchSemaphore(value: 0)
        Task { try? await stream?.stopCapture(); done.signal() }
        done.wait()
    }
    /// Later frames are compared with what is on screen now.
    func mark() { queue.sync { reference = last; frames.removeAll(keepingCapacity: true) } }
    func take() -> [Frame] { queue.sync { frames } }

    func stream(_: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of _: SCStreamOutputType) {
        guard let info = (CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              (info[.status] as? Int) == SCFrameStatus.complete.rawValue,
              let shown = info[.displayTime] as? UInt64, let pixels = CMSampleBufferGetImageBuffer(buffer) else { return }
        CVPixelBufferLockBaseAddress(pixels, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
        let row = CVPixelBufferGetBytesPerRow(pixels)
        let base = CVPixelBufferGetBaseAddress(pixels)!.assumingMemoryBound(to: UInt8.self)
        var green = [UInt8](repeating: 0, count: Eye.width * Eye.height)
        for y in 0..<Eye.height { for x in 0..<Eye.width { green[y * Eye.width + x] = base[y * row + x * 4 + 1] } }
        func differing(_ other: [UInt8]) -> Double {
            guard other.count == green.count else { return 0 }
            var n = 0
            for i in 0..<green.count where abs(Int(green[i]) - Int(other[i])) > 6 { n += 1 }
            return Double(n) / Double(green.count)
        }
        let seen = probes.map { p -> Double in
            // The mean of a 9 x 9 patch.
            let cx = Int(p.x / screen.width * CGFloat(Eye.width)), cy = Int(p.y / screen.height * CGFloat(Eye.height))
            var sum = 0, n = 0
            for y in max(0, cy - 4)...min(Eye.height - 1, cy + 4) { for x in max(0, cx - 4)...min(Eye.width - 1, cx + 4) {
                sum += Int(green[y * Eye.width + x]); n += 1
            } }
            return Double(sum) / Double(n)
        }
        frames.append(Frame(at: ms(ofMach: shown), changed: differing(reference), step: differing(last), probes: seen))
        last = green
    }
}

// MARK: - Running the target

struct Failure: Error, CustomStringConvertible { let description: String }

/// Where the pid of a target started as a child is noted for the next run of this program.
func pidFile(_ t: Target) -> URL { URL(fileURLWithPath: NSTemporaryDirectory() + "pixbench-\(t.name).pid") }

func running(_ t: Target) -> pid_t? {
    if t.binary != nil {
        guard let text = try? String(contentsOf: pidFile(t), encoding: .utf8), let p = pid_t(text), kill(p, 0) == 0 else { return nil }
        var path = [CChar](repeating: 0, count: 4096)
        proc_pidpath(p, &path, 4096)
        return String(cString: path) == t.binary ? p : nil
    }
    return NSRunningApplication.runningApplications(withBundleIdentifier: t.bundle).first { !$0.isTerminated }?.processIdentifier
}

/// Quits the target as its menu does. Never kills an instance this program did not start.
func quitTarget(_ t: Target) throws {
    guard let p = running(t) else { return }
    if t.binary != nil {
        kill(p, SIGTERM)
    } else {
        guard let app = NSRunningApplication(processIdentifier: p) else { return }
        app.terminate()
    }
    guard wait(8000, every: 20, { kill(p, 0) != 0 }) != nil else { throw Failure(description: "\(t.name) did not quit") }
}

func launch(_ t: Target, home: URL) throws -> pid_t {
    try FileManager.default.createDirectory(at: home.appendingPathComponent("shots"), withIntermediateDirectories: true)
    if !FileManager.default.fileExists(atPath: home.appendingPathComponent(".configured").path) {
        try t.config(home)
        FileManager.default.createFile(atPath: home.appendingPathComponent(".configured").path, contents: nil)
    }
    if let binary = t.binary {
        let child = Process()
        child.executableURL = URL(fileURLWithPath: binary)
        child.environment = ProcessInfo.processInfo.environment.merging(["HOME": home.path]) { $1 }
        child.standardOutput = FileHandle.nullDevice
        child.standardError = FileHandle.nullDevice
        try child.run()
        try String(child.processIdentifier).write(to: pidFile(t), atomically: true, encoding: .utf8)
        return child.processIdentifier
    }
    let config = NSWorkspace.OpenConfiguration()
    config.environment = ["HOME": home.path]
    config.activates = false
    config.addsToRecentItems = false
    var p: pid_t = 0
    var failure: Error?
    let ready = DispatchSemaphore(value: 0)
    NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: t.path), configuration: config) { app, error in
        p = app?.processIdentifier ?? 0
        failure = error
        ready.signal()
    }
    ready.wait()
    if let failure { throw failure }
    return p
}

/// Drops the app's own files from the page cache, and tells how much stayed in it. The dyld
/// shared cache, code-signature and LaunchServices caches stay warm: only a reboot clears them.
func evict(_ path: String) -> Double {
    var resident = 0, total = 0
    let page = Int(getpagesize())
    guard let files = FileManager.default.enumerator(atPath: path) else { return -1 }
    for case let file as String in files {
        let full = path + "/" + file
        var st = stat()
        guard lstat(full, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG, st.st_size > 0 else { continue }
        let fd = open(full, O_RDONLY)
        guard fd >= 0 else { continue }
        defer { close(fd) }
        let size = Int(st.st_size), pages = (size + page - 1) / page
        guard let map = mmap(nil, size, PROT_READ, MAP_SHARED, fd, 0), map != MAP_FAILED else { continue }
        msync(map, size, MS_INVALIDATE)
        var state = [CChar](repeating: 0, count: pages)
        mincore(map, size, &state)
        resident += state.reduce(0) { $0 + (($1 & 1) != 0 ? 1 : 0) }
        total += pages
        munmap(map, size)
    }
    return total == 0 ? -1 : Double(resident) / Double(total)
}

// MARK: - Pasteboard

/// What the user had copied, put back at the end. It never leaves memory.
struct SavedPasteboard {
    let items: [[NSPasteboard.PasteboardType: Data]]
    init() {
        items = (NSPasteboard.general.pasteboardItems ?? []).map { item in
            Dictionary(uniqueKeysWithValues: item.types.compactMap { t in item.data(forType: t).map { (t, $0) } })
        }
    }
    func restore() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects(items.map { saved in
            let item = NSPasteboardItem()
            for (t, d) in saved { item.setData(d, forType: t) }
            return item
        })
    }
}

/// The copied picture, decoded: its size in pixels and the time reading it took.
func readCopiedImage() -> (ms: Double, width: Int, height: Int, types: [String]) {
    let board = NSPasteboard.general
    let t = now()
    let data = board.data(forType: .png) ?? board.data(forType: .tiff)
    let took = now() - t
    let rep = data.flatMap { NSBitmapImageRep(data: $0) }
    return (took, rep?.pixelsWide ?? 0, rep?.pixelsHigh ?? 0, (board.types ?? []).map(\.rawValue))
}

// MARK: - One capture

enum Action: String { case copy, cancel, save, pin }
let keyReturn: CGKeyCode = 36, keyEscape: CGKeyCode = 53, keyS: CGKeyCode = 1, keyT: CGKeyCode = 17

struct Contaminated: Error {}

func rect(_ name: String) -> CGRect {
    if name == "full" { return screen }
    let p = name.split(separator: "x").compactMap { Double($0) }
    return CGRect(x: (screen.width - p[0]) / 2, y: (screen.height - p[1]) / 2, width: p[0], height: p[1]).integral
}

func openOverlay(_ t: Target, _ p: pid_t) throws -> (pressed: Double, shown: Double) {
    guard overlay(of: p) == nil else { throw Failure(description: "the last capture is still open") }
    let pressed = key(t.hotkey, .maskCommand)
    guard let shown = wait(4000, every: 0.3, { overlay(of: p) != nil }) else { throw Failure(description: "no overlay") }
    return (pressed, shown)
}
/// A right click cancels in both apps. Snipaste does not take a synthetic Esc here.
@discardableResult func rightClick() -> Double {
    let at = CGEvent(source: nil)?.location ?? .zero
    let start = now()
    for type in [CGEventType.rightMouseDown, .rightMouseUp] {
        post(CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: at, mouseButton: .right))
        pause(20)
    }
    return start
}
/// Leaves the capture without a picture; the first click may only clear the selection.
func leaveOverlay(_ p: pid_t) {
    for _ in 0..<4 where overlay(of: p) != nil {
        rightClick()
        _ = wait(700, every: 2) { overlay(of: p) == nil }
    }
}

func shots(_ home: URL) -> Set<String> {
    Set((try? FileManager.default.contentsOfDirectory(atPath: home.appendingPathComponent("shots").path)) ?? [])
}

/// Hotkey, selection, action, and back to idle. `think` is the time between a user's steps.
func capture(_ t: Target, _ p: pid_t, home: URL, size: String, action: Action, think: Double, verify: Bool) throws -> [String: Any] {
    let started = now()
    let before = counters(p)
    let filesBefore = action == .save ? shots(home) : []
    var out: [String: Any] = ["kind": "capture", "app": t.name, "size": size, "action": action.rawValue]
    // On card A, so that both apps start by picking out the same window.
    mouse(.mouseMoved, CGPoint(x: cardA.midX, y: cardA.midY))
    pause(60)
    let opened = try openOverlay(t, p)
    out["hotkey_to_window_ms"] = opened.shown - opened.pressed
    pause(think)
    let r = rect(size)
    let end = CGPoint(x: min(r.maxX, screen.maxX - 1), y: min(r.maxY, screen.maxY - 1))
    if action != .cancel {
        drag(from: r.origin, to: end)
        pause(think)
    }
    let change = NSPasteboard.general.changeCount
    guard overlay(of: p) != nil else { throw Failure(description: "the overlay closed by itself") }
    var acted = 0.0
    switch action {
    case .copy:
        acted = key(keyReturn)
        guard let done = wait(5000, every: 0.2, { NSPasteboard.general.changeCount != change }) else {
            leaveOverlay(p)
            throw Failure(description: "nothing was copied")
        }
        out["copy_ms"] = done - acted
        if verify {
            // The count goes up when the board is cleared, before the picture is on it.
            _ = wait(3000, every: 0.2) { NSPasteboard.general.availableType(from: [.png, .tiff]) != nil }
            let image = readCopiedImage()
            out["copy_ready_ms"] = now() - acted
            out["copy_read_ms"] = image.ms
            out["pixels"] = [image.width, image.height]
            out["types"] = image.types
        }
    case .save:
        acted = key(keyS, t.name == "snipaste" ? [.maskCommand, .maskShift] : .maskCommand)
        let dir = home.appendingPathComponent("shots")
        // Complete when it decodes to the end, not when its name appears.
        guard let done = wait(5000, every: 0.5, {
            guard let name = shots(home).subtracting(filesBefore).first(where: { $0.hasSuffix(".png") }),
                  let d = try? Data(contentsOf: dir.appendingPathComponent(name)) else { return false }
            return d.suffix(8) == Data([0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82])
        }) else {
            leaveOverlay(p)
            throw Failure(description: "nothing was saved")
        }
        out["save_ms"] = done - acted
        for name in shots(home).subtracting(filesBefore) {
            let url = dir.appendingPathComponent(name)
            out["file_kib"] = Double((try? Data(contentsOf: url).count) ?? 0) / 1024
            if let rep = (try? Data(contentsOf: url)).flatMap({ NSBitmapImageRep(data: $0) }) { out["pixels"] = [rep.pixelsWide, rep.pixelsHigh] }
            let keep = option("keep", "")
            if !keep.isEmpty { try? Data(contentsOf: url).write(to: URL(fileURLWithPath: keep)) }
            try? FileManager.default.removeItem(at: url)
        }
    case .pin:
        let had = Set(pins(of: p).map(\.id))
        acted = key(keyT, t.name == "snipaste" ? .maskCommand : [])
        guard let done = wait(5000, every: 0.3, { pins(of: p).contains { !had.contains($0.id) } }) else {
            leaveOverlay(p)
            throw Failure(description: "nothing was pinned")
        }
        out["pin_ms"] = done - acted
    case .cancel:
        acted = rightClick()
    }
    if wait(1000, every: 0.5, { overlay(of: p) == nil }) == nil { leaveOverlay(p) }
    out["close_ms"] = now() - acted
    pause(120)
    let after = counters(p)
    for k in ["cpu_ms", "gpu_ms", "energy_mj", "instructions_m", "disk_write_mb"] {
        if let a = after[k] as? Double, let b = before[k] as? Double { out[k] = a - b }
    }
    out["footprint_before_mb"] = before["footprint_mb"]
    out["footprint_after_mb"] = after["footprint_mb"]
    if lastHuman > started { throw Contaminated() }
    return out
}

func closePin(_ p: pid_t, _ pin: Win) -> Double? {
    // Both apps close a pin with Esc once it was clicked.
    click(CGPoint(x: pin.frame.midX, y: pin.frame.midY))
    pause(120)
    let t = key(keyEscape)
    return wait(1500, every: 0.5) { !pins(of: p).contains { $0.id == pin.id } }.map { $0 - t }
}

/// Runs `body` until it was not disturbed by the user, at most `tries` times.
func undisturbed(_ p: pid_t, tries: Int = 4, _ body: () throws -> Void) {
    for attempt in 1...tries {
        waitForQuiet()
        do { try body(); return } catch is Contaminated {
            note("run disturbed by the user, repeating")
        } catch {
            note("attempt \(attempt): \(error)")
            emit(["kind": "error", "what": "\(error)", "attempt": attempt])
        }
        leaveOverlay(p)
        focusFixture()
        pause(400)
    }
}

// MARK: - Commands

let arguments = CommandLine.arguments
func option(_ name: String, _ fallback: String) -> String {
    guard let i = arguments.firstIndex(of: "--" + name), i + 1 < arguments.count else { return fallback }
    return arguments[i + 1]
}

func environmentRecord() -> [String: Any] {
    func sys(_ k: String) -> String {
        var size = 0
        sysctlbyname(k, nil, &size, nil, 0)
        var b = [CChar](repeating: 0, count: max(1, size))
        sysctlbyname(k, &b, &size, nil, 0)
        return String(cString: b)
    }
    func version(_ t: Target) -> String {
        Bundle(path: t.path)?.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?"
    }
    let mode = CGDisplayCopyDisplayMode(CGMainDisplayID())
    return ["kind": "environment", "cpu": sys("machdep.cpu.brand_string"), "os": ProcessInfo.processInfo.operatingSystemVersionString,
            "memory_gb": ProcessInfo.processInfo.physicalMemory >> 30, "points": [screen.width, screen.height],
            "pixels": [mode?.pixelWidth ?? 0, mode?.pixelHeight ?? 0], "refresh_hz": NSScreen.main?.maximumFramesPerSecond ?? 0,
            "thermal": ProcessInfo.processInfo.thermalState.rawValue, "low_power": ProcessInfo.processInfo.isLowPowerModeEnabled,
            "pixpaste": version(targets["pixpaste"]!), "snipaste": version(targets["snipaste"]!),
            "date": ISO8601DateFormatter().string(from: Date())]
}

func startup(_ t: Target, home: URL, n: Int, cold: Bool) throws {
    for i in 0..<n {
        waitForQuiet()
        try quitTarget(t)
        pause(700)
        let resident = cold ? evict(t.path) : -1
        focusFixture()
        pause(200)
        FixtureWindow.leaked = []
        let begin = now()
        var p: pid_t = 0
        let launched = DispatchSemaphore(value: 0)
        var failure: Error?
        DispatchQueue.global(qos: .userInitiated).async {
            do { p = try launch(t, home: home) } catch { failure = error }
            launched.signal()
        }
        // The shortcut is pressed over and over: until the app takes it, it lands in the fixture.
        var found: pid_t = 0, spawned = 0.0, shown = 0.0
        var sampler: Sampler?
        let end = now() + 15000
        while now() < end {
            if found == 0, let q = t.binary != nil ? running(t) : pid(named: URL(fileURLWithPath: t.path).deletingPathExtension().lastPathComponent) {
                found = q
                spawned = now()
                sampler = Sampler(q, every: 2)
            }
            if found != 0 {
                if overlay(of: found) != nil { shown = now(); break }
                let e = CGEvent(keyboardEventSource: source, virtualKey: t.hotkey, keyDown: true)
                e?.flags = .maskCommand
                post(e)
                pause(4)
                let u = CGEvent(keyboardEventSource: source, virtualKey: t.hotkey, keyDown: false)
                u?.flags = .maskCommand
                post(u)
            }
            pause(4)
        }
        launched.wait()
        if let failure { throw failure }
        _ = p
        pause(300)
        leaveOverlay(found)
        let rows = sampler?.stop() ?? []
        let c = counters(found)
        guard shown > 0, lastHuman < begin else { emit(["kind": "error", "what": "startup run \(i) discarded"]); continue }
        // Up to the last press nobody took.
        let ready = FixtureWindow.leaked.last ?? spawned
        let upToReady = rows.filter { $0[0] <= ready + 10 }
        emit(["kind": "startup", "app": t.name, "cold": cold, "run": i, "cached_before": resident,
              "spawn_ms": spawned - begin, "hotkey_ready_ms": ready - begin,
              "first_overlay_ms": shown - begin, "presses_leaked": FixtureWindow.leaked.count,
              "cpu_to_ready_ms": upToReady.last?[2] ?? -1, "footprint_at_ready_mb": upToReady.last?[1] ?? -1,
              "disk_read_mb": c["disk_read_mb"] ?? -1])
    }
}

/// Frame times of the overlay appearing, a window highlight, a resize and a pin's move.
func smooth(_ t: Target, _ p: pid_t, home: URL, n: Int) throws {
    let eye = Eye()
    let park = CGPoint(x: cardA.midX, y: cardA.midY), other = CGPoint(x: cardB.minX + 60, y: cardB.minY + 60)
    // In card B but away from the pointer, its magnifier and the labels.
    eye.probes = [CGPoint(x: cardB.maxX - 40, y: cardB.maxY - 40), CGPoint(x: cardA.minX + 30, y: cardA.minY + 30)]
    try eye.start()
    defer { eye.stop() }
    for i in 0..<n {
        undisturbed(p) {
            let started = now()
            leaveOverlay(p)
            focusFixture()
            mouse(.mouseMoved, park)
            pause(600)
            eye.mark()
            var out: [String: Any] = ["kind": "smooth", "app": t.name, "run": i]
            // 1. From the key to the first frame that shows the capture.
            let pressed = key(t.hotkey, .maskCommand)
            guard wait(4000, every: 2, { overlay(of: p) != nil }) != nil else { throw Failure(description: "no overlay") }
            pause(700)
            let appearing = eye.take()
            if let f = appearing.first(where: { $0.at > pressed && $0.changed > 0.02 }) { out["hotkey_to_frame_ms"] = f.at - pressed }
            if let settled = appearing.last(where: { $0.step > 0.002 }) { out["hotkey_to_settled_ms"] = settled.at - pressed }
            // 2. From a pointer jump to the other window being picked out.
            var highlight: [Double] = [], react: [Double] = []
            for k in 0..<6 {
                let to = k % 2 == 0 ? other : park
                eye.mark()
                pause(50 + Double((k * 7) % 17))
                let base = eye.take().last?.probes
                let at = mouse(.mouseMoved, to)
                pause(350)
                let f = eye.take()
                if let r = f.first(where: { $0.at > at && $0.changed > 0.0005 }) { react.append(r.at - at) }
                let probe = k % 2 == 0 ? 0 : 1
                if let final = f.last?.probes[probe], let first = base?[probe] ?? f.first?.probes[probe], abs(final - first) > 8 || base == nil,
                   let h = f.first(where: { $0.at > at && abs($0.probes[probe] - final) < 3 }) { highlight.append(h.at - at) }
            }
            out["highlight_ms"] = highlight
            out["pointer_reaction_ms"] = react
            // 3. A steady resize: 120 pointer moves a second for 2 s.
            let a = CGPoint(x: 200, y: 150)
            mouse(.mouseMoved, a); pause(60)
            mouse(.leftMouseDown, a); pause(30)
            eye.mark()
            let c0 = counters(p)
            let t0 = now()
            var k = 0
            while now() - t0 < 2000 {
                let phase = (now() - t0) / 2000 * 4 * Double.pi
                mouse(.leftMouseDragged, CGPoint(x: 800 + 350 * sin(phase), y: 520 + 200 * cos(phase)))
                k += 1
                let next = t0 + Double(k) * 1000 / 120
                pause(next - now())
            }
            let t1 = now()
            let c1 = counters(p)
            let moving = eye.take().filter { $0.at > t0 + 100 && $0.at < t1 && $0.step > 0.0002 }.map(\.at)
            out["drag_frame_times_ms"] = moving.map { $0 - t0 }
            for key in ["cpu_ms", "gpu_ms", "energy_mj"] { out["drag_" + key] = ((c1[key] as? Double) ?? 0) - ((c0[key] as? Double) ?? 0) }
            mouse(.leftMouseUp, CGPoint(x: 800, y: 720))
            pause(250)
            leaveOverlay(p)
            if lastHuman > started { throw Contaminated() }
            emit(out)
        }
    }
}

/// Moves a pin around for 2 s and records its frames.
func pinMove(_ t: Target, _ p: pid_t, home: URL, n: Int) throws {
    let eye = Eye()
    try eye.start()
    defer { eye.stop() }
    for i in 0..<n {
        undisturbed(p) {
            focusFixture()
            _ = try capture(t, p, home: home, size: "640x400", action: .pin, think: 250, verify: false)
            pause(500)
            guard let pin = pins(of: p).first else { throw Failure(description: "no pin") }
            let start = now()
            let c = CGPoint(x: pin.frame.midX, y: pin.frame.midY)
            mouse(.mouseMoved, c); pause(100)
            mouse(.leftMouseDown, c); pause(60)
            eye.mark()
            let c0 = counters(p), t0 = now()
            var k = 0
            while now() - t0 < 2000 {
                let phase = (now() - t0) / 2000 * 4 * Double.pi
                mouse(.leftMouseDragged, CGPoint(x: c.x + 220 * sin(phase), y: c.y + 120 * sin(phase * 2)))
                k += 1
                pause(t0 + Double(k) * 1000 / 120 - now())
            }
            let t1 = now(), c1 = counters(p)
            let moving = eye.take().filter { $0.at > t0 + 100 && $0.at < t1 && $0.step > 0.0002 }.map(\.at)
            mouse(.leftMouseUp, c)
            pause(200)
            let moved = pins(of: p).first?.frame ?? .zero
            let closed = closePin(p, Win(id: pin.id, layer: 0, frame: moved))
            if lastHuman > start { throw Contaminated() }
            emit(["kind": "pin_move", "app": t.name, "run": i, "frame_times_ms": moving.map { $0 - t0 },
                  "cpu_ms": ((c1["cpu_ms"] as? Double) ?? 0) - ((c0["cpu_ms"] as? Double) ?? 0), "close_ms": closed ?? -1])
        }
    }
}

/// Opens `count` pins one after the other, then closes them.
func pinMany(_ t: Target, _ p: pid_t, home: URL, count: Int) {
    func state(_ stage: String) {
        var c = counters(p)
        c["kind"] = "pins"; c["app"] = t.name; c["stage"] = stage; c["open"] = pins(of: p).count
        emit(c)
    }
    state("before")
    for i in 1...count {
        undisturbed(p) {
            focusFixture()
            var r = try capture(t, p, home: home, size: "640x400", action: .pin, think: 200, verify: false)
            r["kind"] = "pin_open"; r["already_open"] = i - 1
            emit(r)
        }
        // Aside, so that the next capture starts on the fixture and every pin can be reached.
        if let top = pins(of: p).first(where: { $0.frame.minX > 300 }) {
            let c = CGPoint(x: top.frame.midX, y: top.frame.midY)
            drag(from: c, to: CGPoint(x: c.x - 360 + CGFloat(i * 12), y: c.y - 200 + CGFloat(i * 22)), steps: 12)
            pause(150)
        }
        if [1, 2, 5, 10, 20].contains(i) { pause(600); state("open") }
    }
    let c0 = counters(p)
    pause(5000)
    let c1 = counters(p)
    emit(["kind": "pins_idle", "app": t.name, "open": pins(of: p).count, "seconds": 5,
          "cpu_ms": ((c1["cpu_ms"] as? Double) ?? 0) - ((c0["cpu_ms"] as? Double) ?? 0)])
    var closing: [Double] = []
    for _ in 0..<(count * 2) {
        waitForQuiet()
        guard let pin = pins(of: p).first else { break }
        if let ms = closePin(p, pin) { closing.append(ms) }
    }
    emit(["kind": "pin_close", "app": t.name, "close_ms": closing, "left": pins(of: p).count])
    for s in [1.0, 5, 15] { pause(s == 1 ? 1000 : (s == 5 ? 4000 : 10000)); state("closed_\(Int(s))s") }
}

/// The full curve of single captures: 1 s before, the capture, and `tail` s after it.
func lifecycle(_ t: Target, _ p: pid_t, home: URL, n: Int, tail: Double) {
    for i in 0..<n {
        undisturbed(p, tries: 3) {
            focusFixture()
            let service = pid(named: "replayd")
            let serviceBefore = service.map { counters($0) }
            let sampler = Sampler(p, every: 5)
            pause(1000)
            let t0 = now()
            var r = try capture(t, p, home: home, size: "640x400", action: .copy, think: 400, verify: false)
            let closed = now()
            pause(tail * 1000)
            let rows = sampler.stop()
            if lastHuman > t0 { throw Contaminated() }
            r["kind"] = "lifecycle"; r["run"] = i; r["closed_ms"] = closed - t0
            r["replayd_cpu_ms"] = ((service.map { counters($0) }?["cpu_ms"] as? Double) ?? 0) - ((serviceBefore?["cpu_ms"] as? Double) ?? 0)
            r["series"] = rows.map { [($0[0] - t0).rounded(), ($0[1] * 100).rounded() / 100, ($0[2] * 10).rounded() / 10] }
            emit(r)
        }
    }
}

func stress(_ t: Target, _ p: pid_t, home: URL, n: Int, mix: Bool) {
    func state(_ i: Int) {
        var c = counters(p)
        c["kind"] = "stress_state"; c["app"] = t.name; c["i"] = i
        emit(c)
    }
    state(0)
    for i in 1...n {
        undisturbed(p) {
            focusFixture()
            let action: Action = mix && i % 10 == 0 ? .pin : (mix && i % 5 == 0 ? .cancel : .copy)
            var r = try capture(t, p, home: home, size: "640x400", action: action, think: 60, verify: false)
            if action == .pin, let pin = pins(of: p).first { r["pin_close_ms"] = closePin(p, pin) ?? -1 }
            r["kind"] = "stress"; r["i"] = i
            emit(r)
        }
        if i == 10 || i % 50 == 0 { state(i) }
        if let r = rusage(p), r.ri_phys_footprint > 4 << 30 {
            emit(["kind": "error", "what": "stopped at \(i): the footprint passed 4 GB", "app": t.name])
            break
        }
    }
    var waited = 0
    for s in [1, 10, 30] { // Seconds of rest after the last capture.
        pause(Double(s - waited) * 1000)
        waited = s
        state(n + s)
    }
}

/// Nothing but the counters; works while the machine is in use.
func idle(_ names: [String], seconds: Double) {
    let list = names.compactMap { n in targets[n].flatMap { t in running(t).map { (t.name, $0) } } }
    let end = now() + seconds * 1000
    let t0 = now()
    while now() < end {
        for (name, p) in list {
            var c = counters(p)
            c["kind"] = "idle"; c["app"] = name; c["t_s"] = (now() - t0) / 1000
            emit(c)
        }
        pause(5000)
    }
}

/// What the system itself needs for a frozen screen: the floor for any app on this machine.
func floorTimes(n: Int) {
    func timed(_ work: @escaping () async throws -> Void) -> Double {
        let done = DispatchSemaphore(value: 0)
        let t = now()
        Task(priority: .userInitiated) { try? await work(); done.signal() }
        done.wait()
        return now() - t
    }
    var content: SCShareableContent!
    for i in 0..<n {
        let list = timed { content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true) }
        let t = now()
        _ = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID)
        let cg = now() - t
        let config = SCStreamConfiguration()
        config.width = Int(screen.width * 2); config.height = Int(screen.height * 2); config.showsCursor = false
        var image: CGImage!
        let filter = SCContentFilter(display: content.displays[0], excludingWindows: [])
        let shot = timed { image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config) }
        let buffer = timed { _ = try await SCScreenshotManager.captureSampleBuffer(contentFilter: filter, configuration: config) }
        let d = now()
        let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        emit(["kind": "floor", "run": i, "sck_content_ms": list, "cg_window_list_ms": cg, "sck_image_ms": shot,
              "sck_buffer_ms": buffer, "to_srgb_rgba_ms": now() - d])
        pause(150)
    }
}

func run() throws {
    guard arguments.count > 1, arguments[1] != "--help" else {
        note("""
        pixbench <command> --app pixpaste|snipaste|rust|built|blood [--n N] [--out FILE.jsonl] [--home DIR]
          env | floor | startup [--cold 1] | capture --size WxH|full --action copy|save|cancel|pin
          smooth | pinmove | pins | lifecycle [--tail S] | stress [--mix 1] | idle [--seconds S] | launch | quit
        """)
        exit(64)
    }
    let command = arguments[1], n = Int(option("n", "10"))!
    if let out = option("out", "").isEmpty ? nil : option("out", "") {
        if !FileManager.default.fileExists(atPath: out) { FileManager.default.createFile(atPath: out, contents: nil) }
        output = FileHandle(forWritingAtPath: out)!
        output.seekToEndOfFile()
    }
    if command == "env" { emit(environmentRecord()); return }
    if command == "floor" { floorTimes(n: n); return }
    if command == "idle" { idle(option("app", "pixpaste,snipaste").split(separator: ",").map(String.init), seconds: Double(option("seconds", "60"))!); return }
    guard let t = targets[option("app", "")] else { throw Failure(description: "--app pixpaste|snipaste|rust|built|blood") }
    let home = URL(fileURLWithPath: option("home", NSTemporaryDirectory() + "pixbench-home-" + t.name))
    if command == "quit" { try quitTarget(t); return }
    if command == "launch" { _ = try launch(t, home: home); return }
    let saved = SavedPasteboard()
    defer { saved.restore() }
    if command == "startup" { try startup(t, home: home, n: n, cold: option("cold", "0") == "1"); return }
    guard let p = running(t) else { throw Failure(description: "\(t.name) is not running; use launch") }
    if let other = targets.values.first(where: { $0.name != t.name && $0.binary != nil }), running(other) != nil {
        note("warning: \(other.name) is running too")
    }
    waitForQuiet()
    focusFixture()
    pause(600)
    switch command {
    case "capture":
        for i in 0..<n {
            undisturbed(p) {
                focusFixture()
                pause(150)
                var r = try capture(t, p, home: home, size: option("size", "640x400"), action: Action(rawValue: option("action", "copy"))!, think: 250, verify: true)
                r["run"] = i
                emit(r)
                if r["action"] as? String == "pin" { while let pin = pins(of: p).first, closePin(p, pin) != nil {} }
                if r["action"] as? String == "save" { pause(700) } // The names have a resolution of a second.
            }
        }
    case "smooth": try smooth(t, p, home: home, n: n)
    case "pinmove": try pinMove(t, p, home: home, n: n)
    case "pins": pinMany(t, p, home: home, count: n)
    case "lifecycle": lifecycle(t, p, home: home, n: n, tail: Double(option("tail", "15"))!)
    case "stress": stress(t, p, home: home, n: n, mix: option("mix", "0") == "1")
    default: throw Failure(description: "unknown command \(command)")
    }
}

setvbuf(stdout, nil, _IOLBF, 0)
mach_timebase_info(&timebase)
let app = NSApplication.shared
let needsScreen = arguments.count > 1 && ["startup", "capture", "smooth", "pinmove", "pins", "lifecycle", "stress"].contains(arguments[1])
app.setActivationPolicy(needsScreen ? .regular : .prohibited)
if needsScreen {
    let idle = [CGEventType.mouseMoved, .keyDown, .leftMouseDown, .scrollWheel]
        .map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min()!
    lastHuman = arguments.contains("--chained") ? -Double.infinity : now() - idle * 1000
    watchHuman()
    showFixture()
}
let worker = Thread {
    var status: Int32 = 0
    do { try run() } catch { note("pixbench: \(error)"); status = 1 }
    exit(status)
}
worker.stackSize = 8 << 20
worker.qualityOfService = .userInteractive
worker.start()
app.run()
