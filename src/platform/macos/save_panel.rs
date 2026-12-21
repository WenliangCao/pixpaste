//! The save panel with its format menu (`showsContentTypes`, macOS 15 and later), which
//! NSH's save dialog does not offer.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseAbort, NSModalResponseOK, NSSavePanel,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;
use pixpaste_core::config::ImageFormat;
use tokio::sync::oneshot;

/// Asks where to save `file_name`, starting in `directory`, with a menu of the image
/// formats on `format`. The answer is the path chosen, its extension the format's,
/// `None` when cancelled, or why the panel did not show.
pub fn ask_save_path(
    title: &str,
    file_name: &str,
    directory: &Path,
    format: ImageFormat,
) -> Result<oneshot::Receiver<Result<Option<PathBuf>, String>>, String> {
    let (answer, answered) = oneshot::channel();
    let (title, file_name, directory) =
        (title.to_owned(), file_name.to_owned(), directory.to_owned());
    // NSH runs the app on its engine thread; AppKit's panels live on the main thread.
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            let _ = answer.send(Err("the main queue is not on the main thread".to_owned()));
            return;
        };
        show(mtm, &title, &file_name, &directory, format, answer);
    });
    Ok(answered)
}

fn show(
    mtm: MainThreadMarker,
    title: &str,
    file_name: &str,
    directory: &Path,
    format: ImageFormat,
    answer: oneshot::Sender<Result<Option<PathBuf>, String>>,
) {
    let panel = NSSavePanel::savePanel(mtm);
    panel.setTitle(Some(&NSString::from_str(title)));
    panel.setCanCreateDirectories(true);
    panel.setNameFieldStringValue(&NSString::from_str(file_name));
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(
        &NSString::from_str(&directory.to_string_lossy()),
        true,
    )));

    let type_of =
        |f: ImageFormat| UTType::typeWithFilenameExtension(&NSString::from_str(f.extension()));
    let types: Vec<Retained<UTType>> = ImageFormat::ALL.into_iter().filter_map(type_of).collect();
    panel.setAllowedContentTypes(&NSArray::from_retained_slice(&types));
    // Before macOS 15 the name's extension is the only way to pick a format.
    if panel.respondsToSelector(sel!(setShowsContentTypes:)) {
        panel.setShowsContentTypes(true);
        panel.setCurrentContentType(type_of(format).as_deref());
    }

    let answer = Cell::new(Some(answer));
    let chosen = panel.clone();
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let path = (response == NSModalResponseOK)
            .then(|| chosen.URL())
            .flatten()
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()));
        let result = if response == NSModalResponseAbort {
            Err("the save panel could not show".to_owned())
        } else {
            Ok(path)
        };
        if let Some(answer) = answer.take() {
            let _ = answer.send(result);
        }
    });
    // A menu bar app is not in front: the panel would open behind the other apps.
    NSApplication::sharedApplication(mtm).activate();
    panel.beginWithCompletionHandler(&handler);
}
