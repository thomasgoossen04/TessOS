//! Signals sent to the test process itself; alone in its binary as listening is process-wide.

#![cfg(unix)]

use std::time::Duration;

use g1_app::{Error, Signal, Signals};

#[test]
fn a_termination_request_arrives_as_a_value() {
    let signals = Signals::listen().expect("listens");
    assert!(matches!(Signals::listen(), Err(Error::AlreadyListening)));
    assert_eq!(signals.try_next(), None);

    let status = std::process::Command::new("kill")
        .args(["-TERM", &std::process::id().to_string()])
        .status()
        .expect("runs kill");
    assert!(status.success());
    let received = signals.wait_timeout(Duration::from_secs(10));
    assert_eq!(received, Some(Signal::Terminate));
}
