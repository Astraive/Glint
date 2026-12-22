use std::process::Command;

#[test]
fn compares_two_real_releases_for_all_fetch_paths() {
    let output = Command::new(env!("CARGO_BIN_EXE_spike-registry-perf"))
        .args(["--entries", "3", "--repeats", "1"])
        .output()
        .expect("launch benchmark");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let result = &report["registries"]["3"];
    assert_ne!(result["revisions"][0], result["revisions"][1]);
    let strategies = &result["strategies"];
    assert_eq!(strategies.as_object().unwrap().len(), 4);
    for strategy in ["index-only", "sparse", "archive", "artifact"] {
        for stage in ["list", "install", "update"] {
            let measurement = &strategies[strategy][stage];
            if strategy == "index-only" && stage != "list" {
                assert!(measurement.is_null());
            } else {
                assert!(measurement["bytes"][1].as_u64().unwrap() > 0);
                assert!(measurement["ms"][1].as_f64().unwrap() > 0.0);
            }
        }
    }
    assert_eq!(
        strategies["index-only"]["list"]["bytes"],
        strategies["artifact"]["list"]["bytes"]
    );
}

#[test]
fn fixture_regressions() {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let result = Command::new(python)
        .args(["-B", "-m", "unittest", "discover", "-s"])
        .arg(env!("CARGO_MANIFEST_DIR"))
        .env(
            "GLINT_FIXTURE_VERIFIER",
            env!("CARGO_BIN_EXE_spike-registry-perf"),
        )
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
