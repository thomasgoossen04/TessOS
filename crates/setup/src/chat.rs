//! App advice from Strata. Suggestions only become package targets through owner selection.

use crate::choices::{Turn, package};
use g1::llm::{Client, DeJson, Format, Message, Request, Schema, SerJson};
use std::time::Duration;
use tess_agent::{CONFIG, Strata};

#[derive(DeJson, Schema, SerJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Advice {
    answer: String,
    packages: Vec<String>,
}

pub(crate) fn ask(turns: &[Turn], question: String) -> Result<Turn, String> {
    let file = std::fs::read_to_string(CONFIG)
        .map_err(|_| "Strata is unavailable. Add package names below or skip this step.")?;
    let client = Strata::parse(&file)?.client(Duration::from_secs(90));
    respond(&client, turns, question)
}

fn respond(client: &Client, turns: &[Turn], question: String) -> Result<Turn, String> {
    let mut messages = vec![Message::system(
        "Help the owner choose desktop apps for TessOS on Arch Linux. Respond with exactly one JSON object and no markdown. \
        Use answer for a plain text recommendation or question in under 60 words, and packages for up to three official Arch repository package names or an empty array. \
        Never install anything. Example: {\"answer\":\"Try VLC for video playback.\",\"packages\":[\"vlc\"]}",
    )];
    for turn in turns.iter().skip(turns.len().saturating_sub(8)) {
        messages.push(Message::user(&turn.question));
        messages.push(Message::assistant(
            Advice {
                answer: turn.answer.clone(),
                packages: turn.packages.clone(),
            }
            .serialize_json(),
        ));
    }
    messages.push(Message::user(&question));
    let mut request = Request {
        messages,
        format: Format::schema::<Advice>(),
        ..Default::default()
    };
    let mut advice = match client
        .chat(&request)
        .and_then(|reply| reply.json::<Advice>())
    {
        Ok(advice) => advice,
        Err(
            g1::llm::Error::Api {
                status: 200 | 400, ..
            }
            | g1::llm::Error::Json { .. },
        ) => {
            request.format = Format::Text;
            let response = client
                .chat(&request)
                .map_err(|e| format!("Strata could not answer. {e}"))?;
            response.json::<Advice>().unwrap_or(Advice {
                answer: response.text,
                packages: Vec::new(),
            })
        }
        Err(e) => return Err(format!("Strata could not answer. {e}")),
    };
    advice.packages.retain(|name| package(name));
    advice.packages.truncate(3);
    advice.packages.sort();
    advice.packages.dedup();
    Ok(Turn {
        question,
        answer: advice.answer,
        packages: advice.packages,
    })
}

pub(crate) fn simulate(question: String) -> Turn {
    let text = question.to_lowercase();
    let mut packages = Vec::new();
    for (keywords, name) in [
        ("music audio", "audacious"),
        ("movie video media", "vlc"),
        ("editor coding code development", "kate"),
        ("photo image drawing art", "krita"),
        ("office document spreadsheet", "libreoffice-fresh"),
        ("chat discord", "discord"),
        ("game gaming", "supertuxkart"),
        ("files manager", "thunar"),
    ] {
        if keywords.split_whitespace().any(|k| text.contains(k)) {
            packages.push(name.to_string());
        }
    }
    let answer = if packages.is_empty() {
        "What do you use most? Try asking about photos, coding, music, videos or office documents."
    } else {
        "These apps match your interests. Choose any you want to include, or tell me what else you need."
    };
    Turn {
        question,
        answer: answer.into(),
        packages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer};

    #[test]
    fn plain_fallback_never_treats_prose_as_a_package() {
        let server = FakeServer::start(vec![
            FakeReply::text("bad response"),
            FakeReply::text("Try installing vlc."),
        ])
        .expect("server");
        let turn = respond(&Client::new(server.options()), &[], "video".into()).expect("answer");
        assert!(turn.packages.is_empty());
        assert_eq!(turn.answer, "Try installing vlc.");
    }

    #[test]
    fn conversation_keeps_context_and_filters_commands() {
        let server = FakeServer::start(vec![FakeReply::text(
            r#"{"answer":"Try VLC","packages":["vlc","--config",";id","vlc","a b","../bin"]}"#,
        )])
        .expect("server");
        let turn = respond(
            &Client::new(server.options()),
            &[simulate("music".into())],
            "and movies?".into(),
        )
        .expect("suggestions");
        assert_eq!(turn.packages, ["vlc"]);
        assert!(server.requests()[0].to_string().contains("music"));
    }
}
