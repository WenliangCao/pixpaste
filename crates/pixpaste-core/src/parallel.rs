//! Work that is the same for many pieces, done by all cores at once.

use std::sync::Mutex;

/// Does `job` for each of `items` and returns the results in their order.
///
/// The threads live only as long as the call. Cores differ in speed, so each takes another
/// item whenever it is done with one.
pub fn on_all_cores<I, T, J>(items: I, job: J) -> Vec<T>
where
    I: ExactSizeIterator + Send,
    T: Send,
    J: Fn(I::Item) -> T + Sync,
{
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let helpers = cores.min(items.len()).saturating_sub(1);
    let items = Mutex::new(items.enumerate());
    let work = || {
        let mut done = Vec::new();
        loop {
            // Only for as long as it takes to get the item: the job runs unlocked.
            let next = items.lock().expect("taking an item does not panic").next();
            let Some((i, item)) = next else { break done };
            done.push((i, job(item)));
        }
    };
    let mut done = std::thread::scope(|scope| {
        let helpers: Vec<_> = (0..helpers).map(|_| scope.spawn(work)).collect();
        let mut done = work();
        for helper in helpers {
            done.extend(helper.join().expect("a job panicked"));
        }
        done
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_done_once_and_the_results_keep_their_order() {
        for count in [0, 1, 7, 1000] {
            let doubled = on_all_cores(0..count, |i| i * 2);
            assert_eq!(doubled, (0..count).map(|i| i * 2).collect::<Vec<_>>());
        }
        let mut numbers = [1; 100];
        on_all_cores(numbers.chunks_mut(7), |chunk| chunk.fill(2));
        assert_eq!(numbers, [2; 100]);
    }
}
