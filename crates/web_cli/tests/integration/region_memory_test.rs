use tsrs_core::alloc_slice;
use tsrs_core::arena::Region;

/// A region with a text that takes a little more than two pages, as the files of a project lie next to each other.
fn region(byte: u8) -> (Region, &'static [u8]) {
    let region = Region::new(10_000);
    let text = {
        let _scope = region.enter();
        alloc_slice(&[byte; 10_000])
    };
    region.trim();
    (region, text)
}

/// Megabytes of memory of this process that are not of the executable.
#[cfg(target_os = "linux")]
fn memory() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("RssAnon:")).unwrap();
    line.trim().trim_end_matches(" kB").parse::<usize>().unwrap() / 1024
}

#[test]
fn a_region_that_lives_does_not_keep_the_memory_of_its_neighbours() {
    let (mut kept, mut even, mut odd) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..8_000 {
        let one = region(1);
        match i % 16 {
            0 => kept.push(one),
            i if i % 2 == 0 => even.push(one),
            _ => odd.push(one),
        }
    }
    #[cfg(target_os = "linux")]
    let before = memory();
    // No two neighbours at first, then those between them.
    drop(even);
    drop(odd);
    #[cfg(target_os = "linux")]
    {
        let after = memory();
        assert!(after + 60 < before, "72 of {before} MB were freed, but {after} MB are in use");
    }
    assert!(kept.iter().all(|(_, text)| text.iter().all(|&byte| byte == 1)));
    drop(kept);
    // These lie where the others were.
    let again: Vec<_> = std::iter::repeat_with(|| region(2)).take(8_000).collect();
    assert!(again.iter().all(|(_, text)| text.iter().all(|&byte| byte == 2)));
}
