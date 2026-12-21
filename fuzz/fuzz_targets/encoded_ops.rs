#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Decode arbitrary bytes and drive the harness action-delivery loop.
    // Malformed tails are ignored by the lenient decoder; the harness
    // stops after a bounded number of frames and asserts transform
    // finiteness. libFuzzer's own timeout catches any hang.
    bevy_playtest_tooling::fuzz::fuzz_encoded_ops(data);
});
