//! The client against the scripted fake server: chat, streaming, tools, structured output,
//! embeddings, errors, cancellation and timeouts.

use std::thread;
use std::time::{Duration, Instant};

use g1_llm::{
    Client, DeJson, Error, Event, FakeChat, FakeReply, FakeServer, FinishReason, Format, JsonValue,
    Message, Options, Request, Schema, Tool, ToolCall,
};

#[derive(Debug, PartialEq, Schema, DeJson)]
#[llm(crate = g1_llm)]
#[nserde(crate = "g1_llm::nanoserde")]
enum Sentiment {
    Positive,
    Neutral,
    #[nserde(rename = "bad")]
    Negative,
}

/// A short review
/// of something.
#[derive(Debug, PartialEq, Schema, DeJson)]
#[llm(crate = g1_llm)]
#[nserde(crate = "g1_llm::nanoserde")]
struct Review {
    /// Overall sentiment.
    sentiment: Sentiment,
    /// Score from 1 to 10.
    score: u8,
    #[nserde(rename = "text")]
    summary: String,
    caveat: Option<String>,
    tags: Vec<String>,
    #[nserde(skip)]
    internal_id: u64,
}

#[derive(Debug, PartialEq, Schema, DeJson)]
#[llm(crate = g1_llm)]
#[nserde(crate = "g1_llm::nanoserde")]
pub struct Weather {
    /// City name.
    pub city: String,
    #[nserde(rename = "type")]
    pub kind: Option<bool>,
}

#[derive(Schema)]
#[llm(crate = g1_llm)]
#[expect(dead_code)]
struct RawName {
    r#type: u32,
}

fn user(text: &str) -> Request {
    Request {
        messages: vec![Message::user(text)],
        ..Default::default()
    }
}

fn start(script: Vec<FakeReply>) -> (FakeServer, Client) {
    let server = FakeServer::start(script).expect("fake server");
    let client = Client::new(server.options());
    (server, client)
}

#[test]
fn derived_schema_follows_docs_and_nserde() {
    assert_eq!(
        Review::schema().to_string(),
        concat!(
            r#"{"type":"object","description":"A short review of something.","properties":{"#,
            r#""sentiment":{"type":"string","enum":["Positive","Neutral","bad"],"description":"Overall sentiment."},"#,
            r#""score":{"type":"integer","description":"Score from 1 to 10."},"#,
            r#""text":{"type":"string"},"#,
            r#""caveat":{"anyOf":[{"type":"string"},{"type":"null"}]},"#,
            r#""tags":{"type":"array","items":{"type":"string"}}},"#,
            r#""required":["sentiment","score","text","caveat","tags"],"additionalProperties":false}"#
        )
    );
    let raw = RawName::schema();
    assert!(raw.get("properties").and_then(|p| p.get("type")).is_some());
}

#[test]
fn chat_returns_the_whole_answer_with_usage() {
    let (server, client) = start(vec![FakeReply::text("Hello there, friend.")]);
    let response = client.chat(&user("say hi to me")).expect("chat");
    assert_eq!(response.text, "Hello there, friend.");
    assert_eq!(response.finish_reason, FinishReason::Stop);
    assert_eq!(response.model, "fake");
    assert_eq!(response.usage.input_tokens, 4);
    assert_eq!(response.usage.output_tokens, 3);
    assert!(response.usage.time_to_first_token.is_some());
    assert!(response.usage.duration >= response.usage.time_to_first_token.expect("ttft"));

    let sent = &server.requests()[0];
    assert_eq!(sent.get("model").and_then(JsonValue::as_str), Some("fake"));
    assert_eq!(sent.get("stream").and_then(JsonValue::as_bool), Some(true));
}

#[test]
fn chat_stream_delivers_pieces_in_order() {
    let (_server, client) = start(vec![FakeReply::Chat(FakeChat {
        reasoning: "hmm".into(),
        text: "one two three".into(),
        delay: Duration::from_millis(20),
        ..Default::default()
    })]);
    let mut pieces = Vec::new();
    let response = client
        .chat_stream(&user("count"), |event| match event {
            Event::Text(text) => pieces.push(text),
            Event::Reasoning(text) => pieces.push(format!("<{text}>")),
            Event::ToolCall { .. } => {}
        })
        .expect("stream");
    assert_eq!(pieces, ["<hmm>", "one ", "two ", "three"]);
    assert_eq!(response.text, "one two three");
    assert_eq!(response.reasoning, "hmm");
    assert_eq!(response.usage.output_tokens, 4);
    let ttft = response.usage.time_to_first_token.expect("ttft");
    assert!(ttft >= Duration::from_millis(20));
    assert!(response.usage.duration >= Duration::from_millis(80));
}

#[test]
fn tool_calls_round_trip() {
    let (server, client) = start(vec![
        FakeReply::tool_call("weather", r#"{"city":"Gent","type":null}"#),
        FakeReply::text("It is sunny in Gent."),
    ]);
    let mut request = Request {
        tools: vec![Tool::new::<Weather>("weather", "Current weather in a city")],
        ..user("weather in Gent?")
    };
    let response = client.chat(&request).expect("first turn");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    let call = &response.tool_calls[0];
    assert_eq!(call.name, "weather");
    let args: Weather = call.args().expect("args");
    assert_eq!(
        args,
        Weather {
            city: "Gent".into(),
            kind: None
        }
    );

    request.messages.push(response.message());
    request.messages.push(Message::tool_result(call, "sunny"));
    let answer = client.chat(&request).expect("second turn");
    assert_eq!(answer.text, "It is sunny in Gent.");

    let sent = server.requests();
    let tool = &sent[0].get("tools").expect("tools").items()[0];
    assert_eq!(
        tool.get("function")
            .and_then(|f| f.get("parameters"))
            .map(ToString::to_string),
        Some(Weather::schema().to_string())
    );
    let messages = sent[1].get("messages").expect("messages").items();
    assert_eq!(
        messages[2].get("tool_call_id").and_then(JsonValue::as_str),
        Some("call_1")
    );
}

#[test]
fn streamed_tool_call_arguments_arrive_in_pieces() {
    let (_server, client) = start(vec![FakeReply::Chat(FakeChat {
        tool_calls: vec![
            ToolCall {
                id: "a".into(),
                name: "first".into(),
                arguments: r#"{"city":"Ålesund"}"#.into(),
            },
            ToolCall {
                id: "b".into(),
                name: "second".into(),
                arguments: "{}".into(),
            },
        ],
        ..Default::default()
    })]);
    let mut pieces = 0;
    let response = client
        .chat_stream(&user("two tools"), |event| {
            if matches!(event, Event::ToolCall { .. }) {
                pieces += 1;
            }
        })
        .expect("stream");
    assert_eq!(pieces, 4);
    assert_eq!(response.tool_calls[0].arguments, r#"{"city":"Ålesund"}"#);
    assert_eq!(response.tool_calls[1].name, "second");
}

#[test]
fn structured_output_decodes_into_the_type() {
    let (server, client) = start(vec![FakeReply::text(
        "```json\n{\"sentiment\":\"bad\",\"score\":3,\"text\":\"meh\",\"caveat\":null,\"tags\":[\"x\"]}\n```",
    )]);
    let response = client
        .chat(&Request {
            format: Format::schema::<Review>(),
            ..user("review this")
        })
        .expect("chat");
    let review: Review = response.json().expect("json");
    assert_eq!(review.sentiment, Sentiment::Negative);
    assert_eq!(review.tags, ["x"]);
    let format = server.requests()[0]
        .get("response_format")
        .cloned()
        .expect("format");
    assert_eq!(
        format.get("type").and_then(JsonValue::as_str),
        Some("json_schema")
    );
    assert_eq!(
        format
            .get("json_schema")
            .and_then(|s| s.get("strict"))
            .and_then(JsonValue::as_bool),
        Some(true)
    );
}

#[test]
fn embeddings_keep_input_order() {
    let (server, client) = start(vec![FakeReply::Embeddings(vec![
        vec![1.0, 0.0],
        vec![0.5, 0.25],
    ])]);
    let embeddings = client.embed(&["a b", "c"]).expect("embed");
    assert_eq!(embeddings.vectors, [vec![1.0, 0.0], vec![0.5, 0.25]]);
    assert_eq!(embeddings.usage.input_tokens, 3);
    assert_eq!(embeddings.model, "fake-embed");
    assert_eq!(
        server.requests()[0]
            .get("model")
            .and_then(JsonValue::as_str),
        Some("fake-embed")
    );
}

#[test]
fn server_errors_become_api_errors() {
    let (_server, client) = start(vec![FakeReply::error(429, "slow down")]);
    match client.chat(&user("hi")) {
        Err(Error::Api { status, message }) => {
            assert_eq!(status, 429);
            assert_eq!(message, "slow down");
        }
        other => panic!("expected an api error, got {other:?}"),
    }
}

#[test]
fn missing_model_is_reported_before_sending() {
    let client = Client::new(Options::default());
    assert!(matches!(client.chat(&user("hi")), Err(Error::NoModel)));
    assert!(matches!(client.embed(&["x"]), Err(Error::NoModel)));
}

#[test]
fn cancel_stops_a_stalled_request() {
    let (_server, client) = start(vec![FakeReply::Stall]);
    let request = user("hello");
    let cancel = request.cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        cancel.cancel();
    });
    let started = Instant::now();
    assert!(matches!(client.chat(&request), Err(Error::Cancelled)));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(matches!(client.chat(&request), Err(Error::Cancelled)));
}

#[test]
fn cancel_from_the_event_callback_stops_the_stream() {
    let (_server, client) = start(vec![FakeReply::text("a b c d e f g h")]);
    let request = user("letters");
    let cancel = request.cancel.clone();
    let mut seen = 0;
    let result = client.chat_stream(&request, |_| {
        seen += 1;
        if seen == 2 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(seen, 2);
}

#[test]
fn timeout_bounds_the_whole_request() {
    let server = FakeServer::start(vec![FakeReply::Stall]).expect("fake server");
    let client = Client::new(Options {
        timeout: Some(Duration::from_millis(100)),
        ..server.options()
    });
    let started = Instant::now();
    assert!(matches!(client.chat(&user("hi")), Err(Error::TimedOut)));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn read_timeout_bounds_the_wait_for_the_next_piece() {
    let server = FakeServer::start(vec![FakeReply::Stall]).expect("fake server");
    let mut options = server.options();
    options.http.read_timeout = Some(Duration::from_millis(100));
    let client = Client::new(options);
    assert!(matches!(client.chat(&user("hi")), Err(Error::TimedOut)));
}

#[test]
fn an_empty_script_answers_with_an_error() {
    let (_server, client) = start(Vec::new());
    assert!(matches!(
        client.chat(&user("hi")),
        Err(Error::Api { status: 500, .. })
    ));
}
