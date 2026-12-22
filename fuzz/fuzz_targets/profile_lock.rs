#![no_main]

#[path = "../../tests/harness/fuzz_checks.rs"]
#[allow(dead_code, reason = "each target runs one of the checks")]
mod fuzz_checks;

libfuzzer_sys::fuzz_target!(|input: &[u8]| fuzz_checks::profile_lock(input));
