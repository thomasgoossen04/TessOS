//! Local bus transport and the identity for EXTERNAL authentication.

use std::io;

#[cfg(windows)]
pub(crate) use std::net::TcpStream as Stream;
#[cfg(unix)]
pub(crate) use std::os::unix::net::UnixStream as Stream;

#[cfg(unix)]
pub(crate) fn connect(kind: &str, address: &[u8]) -> io::Result<(Stream, String)> {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    let stream = match kind {
        "path" => Stream::connect(std::ffi::OsStr::from_bytes(address))?,
        #[cfg(target_os = "linux")]
        "abstract" => {
            use std::os::linux::net::SocketAddrExt;
            Stream::connect_addr(&std::os::unix::net::SocketAddr::from_abstract_name(
                address,
            )?)?
        }
        _ => return Err(io::ErrorKind::Unsupported.into()),
    };
    // SAFETY: geteuid has no arguments or preconditions.
    Ok((stream, unsafe { geteuid() }.to_string()))
}

#[cfg(windows)]
pub(crate) fn connect(_: &str, _: &[u8]) -> io::Result<(Stream, String)> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{Error, transport::Frame};
    use std::{
        io::Write,
        time::{Duration, Instant},
    };

    #[test]
    fn a_timeout_preserves_an_incomplete_header_and_body() {
        let (mut writer, mut reader) = Stream::pair().expect("socket pair");
        let mut frame = Frame::default();
        let data = [
            b'l', 2, 1, 1, 4, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4,
        ];
        for chunk in [&data[..8], &data[8..18]] {
            writer.write_all(chunk).expect("partial write");
            let end = Instant::now() + Duration::from_millis(10);
            assert!(matches!(
                frame.read(&mut reader, Some(end)),
                Err(Error::Timeout)
            ));
        }
        writer.write_all(&data[18..]).expect("last bytes");
        assert_eq!(frame.read(&mut reader, None).expect("frame"), data);
    }
}
