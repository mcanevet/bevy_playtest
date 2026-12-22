//! Output-cap child for the battery's capped stderr capture: writes a GPU
//! marker FIRST, then more stderr than the retained tail cap, so the marker
//! must be evicted from the retained tail (plain crash classification, not
//! GpuMissing). Also exercises bounded capture on a large stderr stream.
fn main() {
    eprintln!("Unable to find a GPU! Make sure you have installed required drivers!");
    let line = "x".repeat(1024);
    let mut stderr = std::io::stderr().lock();
    use std::io::Write;
    for _ in 0..256 {
        let _ = writeln!(stderr, "{line}");
    }
    std::process::exit(101);
}
