//! polkit's own helper, which runs as root, checks the password with PAM and tells polkit. What it
//! says is a line for each message of PAM, and it takes a line for each answer.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};

use g1::uic::tr;

const SOCKET: &str = "/run/polkit/agent-helper.socket";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// It wants an answer, which may be `shown` while it is typed.
    Question {
        text: String,
        shown: bool,
    },
    Note(String),
    Problem(String),
    /// The end, and whether polkit has been told that this is the user.
    Done(bool),
}

fn read(line: &str) -> Option<Said> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (kind, text) = line.split_once(' ').unwrap_or((line, ""));
    let text = text.trim().to_owned();
    Some(match kind {
        "PAM_PROMPT_ECHO_OFF" => Said::Question { text, shown: false },
        "PAM_PROMPT_ECHO_ON" => Said::Question { text, shown: true },
        "PAM_TEXT_INFO" => Said::Note(text),
        "PAM_ERROR_MSG" => Said::Problem(text),
        "SUCCESS" => Said::Done(true),
        "FAILURE" => Said::Done(false),
        _ => return None,
    })
}

/// One attempt to prove who is there. Dropping it ends the attempt.
pub(crate) struct Talk {
    pub(crate) said: Receiver<Said>,
    stream: UnixStream,
}

impl Talk {
    /// `cookie` is polkit's name for the request.
    pub(crate) fn start(user: &str, cookie: &str) -> Result<Talk, String> {
        let stream =
            UnixStream::connect(SOCKET).map_err(|e| tr!("can't ask polkit: {error}", error = e))?;
        Talk::over(stream, user, cookie)
    }

    fn over(stream: UnixStream, user: &str, cookie: &str) -> Result<Talk, String> {
        if [user, cookie].iter().any(|text| text.contains('\n')) {
            return Err(tr!("polkit's request makes no sense"));
        }
        let failed = |e: std::io::Error| tr!("can't ask polkit: {error}", error = e);
        let reader = stream.try_clone().map_err(failed)?;
        let mut talk = Talk {
            said: listen(reader),
            stream,
        };
        talk.answer(&format!("{user}\n{cookie}"))?;
        Ok(talk)
    }

    pub(crate) fn answer(&mut self, text: &str) -> Result<(), String> {
        self.stream
            .write_all(format!("{text}\n").as_bytes())
            .map_err(|e| tr!("can't answer polkit: {error}", error = e))
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        drop(self.stream.shutdown(std::net::Shutdown::Both));
    }
}

fn listen(stream: UnixStream) -> Receiver<Said> {
    let (send, said): (Sender<Said>, _) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if let Some(said) = read(&line) {
                let done = matches!(said, Said::Done(_));
                if send.send(said).is_err() || done {
                    return;
                }
            }
        }
        drop(send.send(Said::Done(false)));
    });
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_question_is_answered_in_a_line() {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        let mut talk = Talk::over(ours, "alex", "1-ab").expect("a talk");
        let mut helper = theirs.try_clone().expect("a clone");
        let mut lines = BufReader::new(theirs).lines();
        let mut line = || lines.next().expect("a line").expect("text");
        assert_eq!((line(), line()), ("alex".into(), "1-ab".into()));
        helper
            .write_all(b"PAM_TEXT_INFO Hello\nnoise\nPAM_PROMPT_ECHO_OFF Password: \n")
            .expect("written");
        let next = |talk: &Talk| {
            talk.said
                .recv_timeout(Duration::from_secs(5))
                .expect("said")
        };
        assert_eq!(next(&talk), Said::Note("Hello".into()));
        let question = Said::Question {
            text: "Password:".into(),
            shown: false,
        };
        assert_eq!(next(&talk), question);
        talk.answer(" a b ").expect("answered");
        assert_eq!(line(), " a b ");
        // A helper that dies has not agreed to anything.
        drop(helper);
        drop(lines);
        assert_eq!(next(&talk), Said::Done(false));
        assert!(Talk::over(UnixStream::pair().expect("a pair").0, "a\nb", "").is_err());
    }
}
