//! Run a copy of this executable and collect its reply.
#![allow(clippy::print_stdout)]

use g1::proc::{Options, capture};
use std::{env, process::Command, time::Duration};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::args_os().nth(1).is_some_and(|arg| arg == "child") {
        println!("hello from the child");
        return Ok(());
    }
    let mut command = Command::new(env::current_exe()?);
    command.arg("child");
    let output = capture(
        command,
        Options {
            timeout: Some(Duration::from_secs(5)),
            ..Default::default()
        },
    )?;
    if !output.status.success() {
        return Err(output.status.to_string().into());
    }
    print!("{}", String::from_utf8(output.stdout)?);
    Ok(())
}
