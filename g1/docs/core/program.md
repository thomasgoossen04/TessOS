# The running program

`g1::current_exe()` is the path to start the program again with, for one that opens its windows or
does part of its work in processes of its own:

```rust,no_run
use std::process::Command;

Command::new(g1_core::current_exe()?).arg("show").spawn()?;
# Ok::<(), std::io::Error>(())
```

On Linux, `std::env::current_exe` returns `/usr/bin/app (deleted)` once an update has replaced the file
of a running program, and starting that fails. g1 returns `/usr/bin/app`, so a program that runs for
days keeps working through updates. What it starts is then the new version: keep what the two say to
each other compatible.

Everywhere else it returns what std does.
