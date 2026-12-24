# g1-llm

`g1-llm` is a client for model servers that speak the OpenAI chat completions API: llama.cpp's
`llama-server`, Ollama, vLLM, LM Studio and hosted APIs. It streams answers as they are generated,
cancels and times out requests, calls tools and asks for structured output with JSON schemas
derived from Rust types, computes embeddings, and reports token counts and speed. A scripted fake
server makes code that uses it testable without a model.

Enable it through the umbrella crate with `features = ["llm"]` (`g1::llm`), or depend on `g1-llm`
directly. It builds on `g1-http` and uses `nanoserde` to decode typed JSON; there is no async
runtime: a request blocks the calling thread.

## Chat

A `Client` talks to one server, described by `Options`: the base URL up to the API version, an
optional API key, and the default chat model. A `Request` is plain data: the messages, and
optionally tools, an output format, sampling settings and extra body members.

```rust,no_run
use g1_llm::{Client, Event, Message, Options, Request};

fn main() -> Result<(), g1_llm::Error> {
    let client = Client::new(Options {
        base_url: "http://127.0.0.1:11434/v1".into(),
        model: "qwen3:8b".into(),
        ..Default::default()
    });
    let request = Request {
        messages: vec![
            Message::system("Answer in one sentence."),
            Message::user("Why is the sky blue?"),
        ],
        max_tokens: Some(200),
        ..Default::default()
    };

    let answer = client.chat(&request)?;
    println!("{}", answer.text);

    client.chat_stream(&request, |event| {
        if let Event::Text(text) = event {
            print!("{text}");
        }
    })?;
    Ok(())
}
```

`chat` returns the whole `Response`; `chat_stream` also calls the closure with each piece as it
arrives (`Event::Text`, `Event::Reasoning` and `Event::ToolCall` pieces), then returns the same
`Response`. Models that think before they answer have their thinking in `Response::reasoning`
when the server reports it separately (`reasoning_content` or `reasoning` in the reply). Both ask
the server to stream, so they measure the time to the first token and can be cancelled at any
point. A server that answers with a single JSON reply instead is accepted too.

To continue a conversation, append `response.message()` and the next user message to
`request.messages`.

`Request::extra` adds members to the request body for settings only some servers know, such as
`("chat_template_kwargs", ...)` for llama.cpp or `("top_k", ...)`. They override members of the
same name.

## Usage numbers

Every `Response` has a `Usage`: the input and output token counts as the server reported them,
the time to the first piece of the answer (text, reasoning or a tool call), and the total
duration.
`Usage::output_tokens_per_second` is the generation speed after the first token.

## Cancellation and timeouts

- `Request::cancel` is a `Cancel` token. Calling `cancel()` on it, or on a clone, from any thread
  (including the `chat_stream` closure) stops the request at once, also while it waits for the
  server to start answering, and the call returns `Error::Cancelled`. A cancelled token cancels
  every later request it is used with.
- `Options::timeout` bounds a whole request; when it passes, the call returns `Error::TimedOut`.
- `Options::http.read_timeout` (five minutes by default) bounds each wait for the next piece of
  the answer, including the first one while the server reads the prompt. It also returns
  `Error::TimedOut`.

## Tools

`#[derive(Schema)]` gives a struct a JSON schema: each field is a required property, doc comments
become descriptions, `Option<T>` may be `null`, and enums of unit variants become string enums.
`#[nserde(rename = "..")]` and `#[nserde(skip)]` are followed, so the schema matches what
`DeJson` reads. Recursive types aren't supported.

`Tool::new::<Args>(name, description)` declares a tool whose arguments are an `Args`. When the
model calls it, `response.tool_calls` holds the calls and `ToolCall::args` decodes the arguments.
Answer each call with `Message::tool_result` and send the conversation again:

```rust,no_run
use g1_llm::{Client, DeJson, Message, Request, Schema, Tool};

#[derive(Schema, DeJson)]
#[llm(crate = g1_llm)]
#[nserde(crate = "g1_llm::nanoserde")]
struct WeatherArgs {
    /// City name, in English.
    city: String,
}

fn ask(client: &Client) -> Result<String, g1_llm::Error> {
    let mut request = Request {
        messages: vec![Message::user("Do I need an umbrella in Gent?")],
        tools: vec![Tool::new::<WeatherArgs>("weather", "Current weather in a city")],
        ..Default::default()
    };
    loop {
        let response = client.chat(&request)?;
        if response.tool_calls.is_empty() {
            return Ok(response.text);
        }
        request.messages.push(response.message());
        for call in &response.tool_calls {
            let args: WeatherArgs = call.args()?;
            let weather = format!("rain in {}", args.city);
            request.messages.push(Message::tool_result(call, weather));
        }
    }
}
```

Through the umbrella crate, leave out `#[llm(crate = g1_llm)]` (the derive uses `::g1::llm`) and
write `#[nserde(crate = "g1::llm::nanoserde")]`. `nanoserde`'s derives for enums name the crate
`nanoserde` whatever that attribute says, so a module that derives `DeJson` on an enum also needs
`use g1::llm::nanoserde;` (or `use g1_llm::nanoserde;`).

## Structured output

`Format::schema::<T>()` asks the server to answer with JSON matching the schema of `T` (in strict
mode), and `Response::json` decodes the text into a `T`, ignoring a Markdown code fence around
it. `Format::Json` asks for any JSON object.

```rust,no_run
use g1_llm::{Client, DeJson, Format, Message, Request, Schema};

/// A verdict on a product review.
#[derive(Schema, DeJson)]
#[llm(crate = g1_llm)]
#[nserde(crate = "g1_llm::nanoserde")]
struct Verdict {
    positive: bool,
    /// From 1 (worst) to 10 (best).
    score: u8,
}

fn judge(client: &Client, review: &str) -> Result<Verdict, g1_llm::Error> {
    let request = Request {
        messages: vec![Message::user(review)],
        format: Format::schema::<Verdict>(),
        ..Default::default()
    };
    client.chat(&request)?.json()
}
```

## Embeddings

`Client::embed(&["first text", "second text"])` returns one vector per input, in order, computed
by `Options::embedding_model`, with the input token count in its `Usage`.

## Testing with the fake server

`FakeServer::start(script)` runs an OpenAI-compatible server on a free localhost port that answers
each request with the next `FakeReply` of the script: `FakeReply::text`, `FakeReply::tool_call`,
`FakeReply::Embeddings`, `FakeReply::error`, or `FakeReply::Stall`, which never answers (for
testing cancellation and timeouts). `FakeReply::Chat(FakeChat { .. })` sets everything at once:
text, reasoning, tool calls, and a `delay` before each streamed word. `server.options()` gives client options pointing at it,
and `server.requests()` returns the JSON bodies it received, to check what was sent. It counts
words as tokens.

```rust
use g1_llm::{Client, FakeReply, FakeServer, Message, Request};

let server = FakeServer::start(vec![FakeReply::text("Hello!")]).expect("fake server");
let client = Client::new(server.options());
let request = Request {
    messages: vec![Message::user("Hi")],
    ..Default::default()
};
assert_eq!(client.chat(&request).expect("chat").text, "Hello!");
assert_eq!(server.requests().len(), 1);
```

## HTTPS

`Client::new` connects over plain HTTP, which is what local servers speak. For a hosted API, build
a `g1_http::Client` with a TLS `Connector` and pass it to `Client::with_http`.

## Errors

`Error` says what failed: `Http` (connecting or reading), `Api` (the server's error status and
message, also for an error sent in the middle of a stream), `Json` (a reply or tool arguments that
don't decode), `Protocol` (a reply without the expected shape), `NoModel`, `Cancelled` and
`TimedOut`.
