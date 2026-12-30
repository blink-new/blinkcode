# Edge cases of `models`

How to read this list: [edge-cases.md](../edge-cases.md).

## Starting agents

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-014 | The agent asks for a model that the account or provider does not have | Definition with `model: opus-99`; also a model id that belongs to another provider | The agent does not start; the error names the file, the line and the valid models; no silent change to the costliest model | money, common | [claude-code#23561](https://github.com/anthropics/claude-code/issues/23561) |

## An agent goes wrong

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-022 | A model stream stops sending but stays open | FakeModel sends 3 text pieces to an agent, then nothing, connection kept open | After the stated idle limit the call is retried; after the last try the agent is failed with "no data for N s"; the parent gets that as an error result | crash or hang, common | [claude-code#83848](https://github.com/anthropics/claude-code/issues/83848) |
| AGENT-023 | The connection sends keep-alives for ever but no content | FakeModel sends an SSE comment `: ping` every 5 s and no event for 10 minutes | Keep-alives don't count as progress; the same limit applies; the row shows how long there was no progress | crash or hang, sometimes | [codex#43022](https://github.com/openai/codex/issues/43022) |
| AGENT-024 | The stream ends in the middle without a finish reason and is taken for a finished answer | FakeModel closes the connection after half a sentence, no finish reason, no usage | Recorded as a broken answer and retried; the parent never receives an empty or half result marked as success | wrong result, common | [opencode#37852](https://github.com/anomalyco/opencode/issues/37852) |
| AGENT-025 | The provider reports an error inside a normal answer and the parent hears "success" | Last message of the agent has `finish_reason: "error"` and empty text | Agent state is failed; the parent's tool result has the error flag and the provider's reason | wrong result, sometimes | [opencode#52378](https://github.com/anomalyco/opencode/issues/52378) |

## Stream framing

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-001 | A multi-byte character is cut between two network reads | Stream the text 銀行送金 🧑‍💻 é and split the body after every single byte (Reply::split_every(1)), then again at 2, 3, 5 and 7 bytes | The text on screen, in the session file and in any file written is byte-identical to the unsplit run; no U+FFFD anywhere | loses data, sometimes | [claude-code#43746](https://github.com/anthropics/claude-code/issues/43746) |
| MODEL-002 | A tool argument holding non-ASCII text is cut in the middle of a character | write call whose arguments hold "送金\n🧑‍💻" sent raw (not \u-escaped), body split so byte E9 ends one read and 8A 80 start the next | The file on disk has exactly the original bytes; a decoder error is reported, never replaced by U+FFFD | loses data, sometimes | [claude-code#43746](https://github.com/anthropics/claude-code/issues/43746) |
| MODEL-003 | A \u surrogate pair is split over two argument deltas | Delta 1 arguments ends with \ud83d and delta 2 starts with \ude00 inside the JSON string | Deltas are joined as raw text and parsed once at the end; the value is 😀 | wrong result, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc8259#section-7) |
| MODEL-004 | A lone surrogate reaches the request body and every later request is refused | Model writes "\ud83d" alone in tool arguments, or a tool output is cut to N UTF-16 units through an emoji; send the next turn | The request body is valid UTF-8 JSON (lone surrogate replaced by U+FFFD in what is sent, original kept in the record); the next turn gets 200 | loses data, sometimes | [claude-code#1709](https://github.com/anthropics/claude-code/issues/1709) |
| MODEL-005 | One event is spread over many reads, and many events come in one read | Send a 200 KB data: line in 1,460-byte pieces, then 500 small events in one 64 KB write | Same events in the same order as the unsplit stream; parse time grows linearly (a 10 MB line parses in under 1 s) | crash or hang, common | ours |
| MODEL-006 | The blank line between events is split between reads | End read 1 with "...}\n" and start read 2 with "\ndata: {" ; repeat with \r\n\r\n cut after each of its four bytes | Exactly one event per block, no "Expected '}'" error and no merged JSON | wrong result, common | [opencode#7692](https://github.com/anomalyco/opencode/issues/7692) |
| MODEL-007 | Lines end in CRLF or in a lone CR | Serve the same recorded stream three times, with \n, \r\n and \r as line ends | All three give the same events | wrong result, sometimes | [html.spec.whatwg.org](https://html.spec.whatwg.org/multipage/server-sent-events.html) |
| MODEL-008 | There is no space after "data:" or there are two | data:{"choices":[...]} and data:  {"choices":[...]} | Both parse; at most one leading space is removed | wrong result, sometimes | [html.spec.whatwg.org](https://html.spec.whatwg.org/multipage/server-sent-events.html) |
| MODEL-009 | One event has several data: lines | data: {"choices":[{"index":0,\ndata: "delta":{"content":"hi"}}]}\n\n | The lines are joined with \n and parsed as one JSON; "hi" is shown once | wrong result, rare | [html.spec.whatwg.org](https://html.spec.whatwg.org/multipage/server-sent-events.html) |
| MODEL-010 | The stream starts with a UTF-8 byte order mark | Body begins EF BB BF 64 61 74 61 3A | The first event is not lost | wrong result, rare | [html.spec.whatwg.org](https://html.spec.whatwg.org/multipage/server-sent-events.html) |
| MODEL-011 | Comments and empty lines come between the pieces of a tool call | Put ": still working\n\n", ": keep-alive\n\n" and "\n\n\n" between two argument deltas | The call is assembled as if they were not there, no empty event is parsed as JSON, and the idle timer restarts | wrong result, common | [api-docs.deepseek.com](https://api-docs.deepseek.com/quick_start/rate_limit) |
| MODEL-012 | Empty lines come before the JSON of an answer that is not a stream | stream:false (compaction, title); server sends "\n" every second for 60 s, then the JSON object | The answer parses; the wait counts as alive | crash or hang, sometimes | [api-docs.deepseek.com](https://api-docs.deepseek.com/quick_start/rate_limit) |
| MODEL-013 | An unknown event type or a chunk without choices appears | event: ping, event: vendor.trace with data {"x":1}, and data {"id":"x","usage":null} between text deltas | They are ignored; the text is complete and no error is shown | crash or hang, common | ours |
| MODEL-014 | A chunk has null where an object or array is expected | "delta":null, "choices":null, "tool_calls":null, "content":null and "usage":null in separate chunks | Each is treated as absent; no panic, no "invalid type: null" | crash or hang, common | [codex#6710](https://github.com/openai/codex/issues/6710) |
| MODEL-015 | The last event has no blank line behind it | Stream ends with data: {"choices":[{"delta":{},"finish_reason":"stop"}]} and a clean end of body, without \n\n and without [DONE] | The final event is still used if its JSON is complete; if it is incomplete the answer is treated as interrupted | wrong result, sometimes | ours |
| MODEL-016 | A 200 answer to a streaming request is plain JSON | Send stream:true; server answers content-type application/json with a whole chat.completion object | The text and tool calls are used, or a clear error says the server ignored streaming; never a hang or an empty answer | crash or hang, sometimes | ours |
| MODEL-017 | The answer is compressed although it is a stream | content-encoding: gzip, then br, then zstd, flushed per event | It is decoded as it comes, or the client sends accept-encoding: identity; raw bytes are never shown | wrong result, rare | [codex#37228](https://github.com/openai/codex/issues/37228) |
| MODEL-018 | Compressed or repeated data unpacks to a huge size | A 5 MB gzip body that unpacks to 5 GB of "a" inside one data: line | The line limit (stated in docs, such as 64 MB) stops the call with an error; memory stays under the documented limit | crash or hang, rare | ours |
| MODEL-019 | A model streams one character per event for a very long answer | 200,000 events of 1 character at 5,000 events a second with a 300 KB reasoning part before them | Key press to screen stays under 16 ms and memory grows with the text, not with the number of events squared | crash or hang, sometimes | [crush#2918](https://github.com/charmbracelet/crush/issues/2918) |
| MODEL-020 | A nested or enormous JSON value arrives in an event | data: followed by 100,000 "[" characters | A parse error for that call; the process does not overflow its stack | crash or hang, rare | ours |

## Stream end

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-021 | The stream is cut without a finish reason | Send 6 text deltas, then close the TCP connection without the final chunk (cut_after(6)) | The turn is marked interrupted, the partial text is kept and labelled, and the call is retried or offered for retry; never reported as done | wrong result, common | [opencode#37852](https://github.com/anomalyco/opencode/issues/37852) |
| MODEL-022 | A subagent's stream is cut while it thinks | Subagent call sends 15 KB of reasoning and then ends cleanly, with no text, usage or finish_reason | The parent gets an error result that names the cut, after the retries; never an empty successful result | wrong result, common | [opencode#37852](https://github.com/anomalyco/opencode/issues/37852) |
| MODEL-023 | The body ends cleanly but in the middle of a tool call | arguments {"command":"rm -rf build/ca then a valid chunked end, no finish_reason | The call is not run; the answer is retried | loses data, sometimes | ours |
| MODEL-024 | [DONE] never comes and the connection stays open | Send finish_reason:"stop" and usage with cost, then keep the socket open without bytes | The turn finishes within 5 s of the final usage instead of waiting for the idle timeout | crash or hang, sometimes | [codex#43140](https://github.com/openai/codex/issues/43140) |
| MODEL-025 | The price comes after the finish reason | finish_reason:"tool_calls", 3 s pause, usage chunk with cost, then [DONE] | The cost of the call is counted; the stream is read past finish_reason | money, common | ours |
| MODEL-026 | The end comes twice | Two chunks with finish_reason:"stop", two usage chunks with the same cost 0.01 and two [DONE] | One message, one turn end, cost +$0.01 | money, sometimes | ours |
| MODEL-027 | Data comes after [DONE] | [DONE], then another content delta "x" and a second [DONE] | The later data is ignored; the next request on the same connection is not disturbed | wrong result, rare | ours |
| MODEL-028 | The finish reason disagrees with the content | A complete tool call followed by finish_reason:"stop" | The call is run | wrong result, common | [opencode#20719](https://github.com/anomalyco/opencode/issues/20719) |
| MODEL-029 | The finish reason promises tool calls and there are none | delta:{} then finish_reason:"tool_calls", no text | Treated as an empty answer: retried a limited number of times, then an error and a non-zero exit code | wrong result, sometimes | [opencode#76164](https://github.com/anomalyco/opencode/issues/76164) |
| MODEL-030 | An unknown finish reason arrives | finish_reason: "sensitive", "network_error", "model_context_window_exceeded", "insufficient_system_resource", "aborted", "eos", "" | Known ones map to refusal, retry, compaction, retry, retry; others show the raw word in the message; none is taken for success with an incomplete answer | wrong result, sometimes | [opencode#44092](https://github.com/anomalyco/opencode/issues/44092) |
| MODEL-031 | Finish_reason comes in the same chunk as the last piece of arguments | {"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"}"}}]},"finish_reason":"tool_calls"} | The last piece is appended before the call is closed | wrong result, common | [vllm#44098](https://github.com/vllm-project/vllm/issues/44098) |
| MODEL-032 | An answer has several choices | Chunks alternate choices[0].index 0 and 1, and one chunk has choices[0].index = 1 only | Only index 0 is used; texts are not mixed | wrong result, rare | ours |

## Stalls

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-033 | The connection is silent for ever after the first tokens | Send 3 deltas, then nothing, with the socket open | After the documented idle limit (at least 90 s, set to 1 s in the test) the call ends as interrupted and is retried; the screen shows the silence before that | crash or hang, common | [claude-code#33949](https://github.com/anthropics/claude-code/issues/33949) |
| MODEL-034 | The server never sends headers | Accept the connection, read the request, answer nothing | A separate limit for the first byte ends the call with the host name and the waiting time; Esc works at any moment | crash or hang, common | [opencode#29548](https://github.com/anomalyco/opencode/issues/29548) |
| MODEL-035 | A slow model is killed by a limit that is too short | Local model that needs 4 minutes to read the prompt before its first byte; hosted model silent for 59 s, then ": still working" every 15 s for 20 minutes | Neither is cut: comments restart the timer, and the first-byte limit can be raised per provider | crash or hang, common | [opencode#17307](https://github.com/anomalyco/opencode/issues/17307) |
| MODEL-036 | Only comments come and never an answer | ": still working" every 15 s for 3 hours | The screen says how long there has been no answer; Esc works; headless mode has an overall time limit option that ends the run with its own exit code | crash or hang, sometimes | ours |
| MODEL-037 | The pause falls between the start of a tool call and its arguments | Send id and name "bash", wait 60 s, then send the arguments | The call is shown as being written; it runs once when complete; Esc in the pause leaves no half call in the history | crash or hang, sometimes | [crush#3178](https://github.com/charmbracelet/crush/issues/3178) |
| MODEL-038 | A whole tool payload comes in one piece after minutes of silence | write call: name, 180 s of comments only, then 80 KB of arguments in one delta | No timeout and no false "stuck" message; elapsed time is shown | crash or hang, sometimes | [vllm#50604](https://github.com/vllm-project/vllm/issues/50604) |
| MODEL-041 | The frozen stream burns CPU | Socket open and silent for 10 minutes, or closed by the peer and still polled | CPU stays under 1% of a core | crash or hang, sometimes | [opencode#29129](https://github.com/anomalyco/opencode/issues/29129) |

## Errors inside a stream

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-043 | An error comes inside a 200 answer | Text "Let me", then {"choices":[{"finish_reason":"error"}],"error":{"code":"stream_interrupted"}}, then {"error":{...}}, then [DONE] | One error message, partial text kept, one retry decision; not two errors | wrong result, common | ours |
| MODEL-044 | The first event of a 200 answer is an error | data: {"error":{"message":"The request queue is full","code":503}} and end | Treated like a real 503: retried with backoff | wrong result, common | [opencode#25884](https://github.com/anomalyco/opencode/issues/25884) |
| MODEL-045 | A failure is hidden in a vendor field | 200 with {"base_resp":{"status_code":1008,"status_msg":"insufficient balance"},"choices":null} | The vendor's message is shown as an error; not an empty answer | wrong result, sometimes | [bifrost#8622](https://github.com/maximhq/bifrost/pull/8622) |
| MODEL-046 | The error object has an unexpected shape | {"error":"boom"}, {"error":null}, {"detail":[{"msg":"x"}]}, {"message":"x"}, [], "" and an error.code that is a number | The status and any text are shown; no parse error covers the real one | confusing, common | [codex#6710](https://github.com/openai/codex/issues/6710) |
| MODEL-047 | Rate limit or overload is told inside the stream | HTTP 200, then event: error {"type":"overloaded_error"} before any text | Retried with backoff like a 529 | wrong result, common | [opencode#21893](https://github.com/anomalyco/opencode/issues/21893) |
| MODEL-050 | An HTML page comes instead of JSON | 403 text/html with a 30 KB "Just a moment..." challenge; 502 text/html from nginx; 200 text/html | One line: status, host, "a proxy or firewall answered", request id if any; the HTML goes only to the log and never to the model | confusing, sometimes | [codex#17860](https://github.com/openai/codex/issues/17860) |
| MODEL-051 | The error text holds terminal codes or is huge | 400 whose message has ESC]52;c;...BEL, ESC[2J and 5 MB of text | Control bytes are removed, the text is cut to a few lines, the clipboard and screen are untouched | security, rare | ours |
| MODEL-052 | The error text repeats the key | 401 {"error":{"message":"Incorrect API key provided: blnk_ak_TESTTESTTEST"}} | Screen, log, session file and headless output show the key masked | security, sometimes | ours |

## Network

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-053 | The laptop sleeps during an answer | SIGSTOP the program for 10 minutes while the server closes the connection, then SIGCONT | Within 10 s of waking the dead stream is noticed (wall clock against monotonic clock) and the call is retried | crash or hang, common | [codex#3355](https://github.com/openai/codex/issues/3355) |
| MODEL-054 | A pooled connection died while the program was idle | Finish a call, drop the server's side silently (iptables DROP) for 6 minutes, send the next message | The call uses a fresh connection or notices within 10 s; no 300 s wait | crash or hang, common | [codex#58830](https://github.com/openai/codex/issues/58830) |
| MODEL-055 | The network changes under a running answer | Switch from Wi-Fi to a phone or start a VPN while text streams: old address gone, no RST | Retried on the new route within the idle limit; the pool is emptied after a connection error | crash or hang, common | [claude-code#37078](https://github.com/anthropics/claude-code/issues/37078) |
| MODEL-056 | A connection reset is not retried | RST before any byte of the answer (ECONNRESET, EPIPE, ETIMEDOUT, "connection closed before message completed") | Retried with backoff, attempt number visible | crash or hang, common | [claude-code#37077](https://github.com/anthropics/claude-code/issues/37077) |
| MODEL-057 | There is no network for a while | Name lookup fails (no route) for 10 minutes in the middle of a long task | The program says it is offline, waits, and goes on when the network is back; the work and the queue are kept | loses data, common | ours |
| MODEL-058 | The HTTP/2 server says goodbye | GOAWAY with last-stream-id below ours; RST_STREAM with REFUSED_STREAM; then with INTERNAL_ERROR in the middle of a body | The first two are retried at once on a new connection; the third is an interrupted answer | crash or hang, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc9113#section-8.7) |
| MODEL-059 | One broken HTTP/2 connection stops all agents | 50 subagents share one connection; stop reading window updates or kill it | All 50 recover on new connections, spread over time; none stays "working" | crash or hang, sometimes | ours |
| MODEL-060 | The server allows few parallel streams | SETTINGS_MAX_CONCURRENT_STREAMS = 10 and 100 subagents start at once | More connections are opened or calls wait visibly; the wait does not count as an idle timeout | crash or hang, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc9113#section-5.1.2) |
| MODEL-061 | IPv6 is advertised but does not work | AAAA record to a black hole, A record that works | The call starts over IPv4 within 1 s (happy eyeballs), not after 75 s | crash or hang, sometimes | [claude-code#120784](https://github.com/anthropics/claude-code/issues/120784) |
| MODEL-062 | The configured address has no server | Base URL http://127.0.0.1:9 in headless mode | Fails within the retry limit, names the URL and the setting it came from, exit code not 0 | crash or hang, common | [codex#64405](https://github.com/openai/codex/issues/64405) |
| MODEL-063 | The base URL is written in another form | https://host/v1/, https://host/v1/chat/completions, https://host, "https://host/v1 " with a space | Works or a message shows the exact URL that was called; no silent 404 | confusing, common | ours |
| MODEL-064 | A redirect would take the key to another host | 307 from the API host to https://evil.example/v1 ; also https to http on the same host | Authorization is not sent to the other host; the call fails with both hosts named | security, rare | ours |
| MODEL-065 | A slow upload is cut off | 30 MB body over a 200 KB/s link; server answers 408 REQUEST_TIMEOUT | Sent again at most a limited number of times with a hint about size; the time of the upload does not count as silence of the model | crash or hang, sometimes | ours |
| MODEL-066 | The server answers and closes before the body is read | Server sends 413 and closes while 20 MB is still being written; the client sees EPIPE | The 413 is read and reported, not "broken pipe" | confusing, sometimes | [opencode#59067](https://github.com/anomalyco/opencode/issues/59067) |
| MODEL-067 | The request body is cut in a long session | Send a 12 MB history 500 times in one process on a reused connection; compare content-length and body | Every body received is complete JSON with a matching length | crash or hang, rare | [codex#47723](https://github.com/openai/codex/issues/47723) |

## Proxy and certificates

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-068 | A proxy is set in the environment | HTTPS_PROXY=http://127.0.0.1:3128 with HTTPS_PROXY, https_proxy and ALL_PROXY each alone | Model calls, sign-in, model list, update check and web fetch all go through it | crash or hang, common | [codex#4242](https://github.com/openai/codex/issues/4242) |
| MODEL-069 | Local servers are sent through the proxy | HTTPS_PROXY and HTTP_PROXY set, NO_PROXY=localhost,127.0.0.1,.corp.example,10.0.0.0/8 ; model at http://127.0.0.1:11434 | Hosts in NO_PROXY are reached directly; loopback is direct even without NO_PROXY | crash or hang, common | [gemini-cli#3340](https://github.com/google-gemini/gemini-cli/issues/3340) |
| MODEL-070 | The proxy wants a password | 407 Proxy-Authenticate: Basic, credentials user:p%40ss in the URL; then NTLM or Negotiate only | Basic works with the decoded password; for the others the message names the proxy and the method; the password is masked everywhere | crash or hang, sometimes | ours |
| MODEL-071 | The proxy variable is empty or broken | HTTPS_PROXY="" ; "proxy:3128" ; "http://[bad" | Empty means no proxy; a missing scheme means http; a broken value is named in the error | crash or hang, sometimes | [opencode#21098](https://github.com/anomalyco/opencode/issues/21098) |
| MODEL-072 | The company replaces certificates | A TLS-intercepting proxy with a root that is only in the system store, or in SSL_CERT_FILE, or in NODE_EXTRA_CA_CERTS | The system store is trusted; an extra file can be named; the failure message says which certificate issuer was refused and how to add it | crash or hang, common | [codex#6849](https://github.com/openai/codex/issues/6849) |
| MODEL-073 | Sign-in or other traffic ignores the extra certificate | With the private root set, run model call, token exchange, MCP over HTTP, web fetch and update check | All use the same trust settings | crash or hang, sometimes | [codex#43381](https://github.com/openai/codex/issues/43381) |
| MODEL-074 | A certificate error is retried for ever | Expired certificate or wrong host name | No endless "reconnecting": one clear error with host and reason after at most one more try | confusing, sometimes | [codex#41275](https://github.com/openai/codex/issues/41275) |
| MODEL-076 | A captive portal answers | Any https host gives a certificate error, any http host gives 302 to http://portal.example/login or 200 HTML | Message says the network wants a sign-in; saved account and session stay; no retry storm | loses data, sometimes | [claude-code#112726](https://github.com/anthropics/claude-code/issues/112726) |
| MODEL-077 | The proxy holds the stream back until it is complete | Proxy buffers the whole body for 4 minutes and removes comments | The answer is accepted when it comes, or the idle error says a proxy may be buffering and how to raise the limit | crash or hang, sometimes | ours |
| MODEL-078 | The proxy cuts long connections | Connection closed after exactly 60 s, every time, on answers of 90 s | After the same cut 3 times the message says so and stops; it does not pay for the same long answer 10 times | money, sometimes | [codex#3478](https://github.com/openai/codex/issues/3478) |

## Tool call assembly

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-079 | Parallel calls come interleaved | index 0 name, index 1 name, then argument pieces 1,0,1,0 | Two calls with the right arguments each | wrong result, common | ours |
| MODEL-080 | Two different calls use one index | index 0 id call_a name read args {"path":"a"}, then index 0 id call_b name read args {"path":"b"} | A new id with a name at the same index starts a new call: two calls run; arguments are not glued to {"path":"a"}{"path":"b"} | wrong result, sometimes | [ollama#15457](https://github.com/ollama/ollama/issues/15457) |
| MODEL-081 | Index is missing, null, text or -1 | tool_calls:[{"id":"c1","function":{...}}] without index; with "index":"0"; with "index":-1 | The call is assembled by id, then by order; no crash | wrong result, sometimes | [GLM-4.5#17](https://github.com/zai-org/GLM-4.5/issues/17) |
| MODEL-082 | Index has gaps or starts at 1 | index values 1 and 3 only; also index 4294967295 | Two calls; no array of 4 billion places is made | crash or hang, sometimes | [vllm#63581](https://github.com/vllm-project/vllm/issues/63581) |
| MODEL-083 | The id is missing or empty | "id":null, "id":"" or no id on any chunk | A unique id is made and used for both the call and its result | wrong result, sometimes | [ollama#6708](https://github.com/ollama/ollama/issues/6708) |
| MODEL-084 | Two calls in one answer have the same id | Both have id "call_1" with different arguments | Each result is sent back with its own unique id; both are run once | wrong result, sometimes | [claude-code#20508](https://github.com/anthropics/claude-code/issues/20508) |
| MODEL-085 | A model uses the same ids again in a later turn | Turn 1 id read:0, turn 2 id read:0 (Kimi numbers its calls) | History sent has unique ids or keeps the pairs apart; no 400 "Duplicate function_call_output" | loses data, sometimes | [opencode#54588](https://github.com/anomalyco/opencode/issues/54588) |
| MODEL-086 | Shortening ids makes them equal | Ids chatcmpl-tool-99557ad6 and chatcmpl-tool-1b22 sent to a provider that wants 9 letters | The mapping stays one to one over 1,000 random ids | wrong result, sometimes | [opencode#58323](https://github.com/anomalyco/opencode/issues/58323) |
| MODEL-087 | Rewriting an id breaks the model that made it | functions.Bash:0 changed to functions_Bash_0 before it is sent back to Kimi | The id goes back in the form it came to the same model | wrong result, sometimes | [litellm#34522](https://github.com/BerriAI/litellm/issues/34522) |
| MODEL-088 | Id and name are repeated in every chunk | Every delta has "id":"c1" and "name":"bash" | Name is "bash", not "bashbashbash"; one call | wrong result, common | [vllm#44098](https://github.com/vllm-project/vllm/issues/44098) |
| MODEL-089 | The name itself comes in pieces | name "read_" then name "file" at one index without arguments between | Either read_file or an unknown-tool result is given; never a crash, and the rule is written in a test | wrong result, rare | ours |
| MODEL-090 | The name is empty | "name":"" with arguments {"path":"a"} | Not run; the model gets an error result that lists valid names, and the history sent back has no empty name | wrong result, sometimes | [codex#7579](https://github.com/openai/codex/issues/7579) |
| MODEL-091 | Tool_calls is an empty array on every chunk | "tool_calls":[] together with content | Treated as no calls; the turn ends normally | crash or hang, common | [opencode#4255](https://github.com/anomalyco/opencode/issues/4255) |
| MODEL-092 | Arguments come as an object | "arguments":{"path":"a.txt"} | Accepted as if it were text; sent back as a string where the API wants one | wrong result, sometimes | ours |
| MODEL-093 | Arguments are empty for a tool without parameters | "arguments":"" ; "null" ; "{}" ; and none at all | All mean an empty object; the history sends "{}" | wrong result, common | ours |
| MODEL-094 | Arguments are JSON inside a string | "\"{\\\"path\\\":\\\"a\\\"}\"" (encoded twice) | Decoded once more only when the result matches the schema | wrong result, sometimes | ours |
| MODEL-095 | The complete arguments are sent again at the end | Pieces {"path": and "a"}, then a last chunk with the whole {"path":"a"} | Not appended to {"path":"a"}{"path":"a"}; or reported as bad JSON and not run with a wrong value | wrong result, sometimes | [vllm#44098](https://github.com/vllm-project/vllm/issues/44098) |
| MODEL-096 | A stray {} stands before or after the real arguments | {}{"path":"a"} and {"path":"a"}{} | The one object that matches the schema is used, with a test for each, or the call is refused; never run with empty arguments | wrong result, sometimes | [opencode#64404](https://github.com/anomalyco/opencode/issues/64404) |
| MODEL-097 | 500 calls come in one answer | 500 read calls with ids c0…c499, then 500 results | At most the documented number run at once, results go back in the order of the calls, input stays responsive, all 500 have a result | crash or hang, sometimes | ours |
| MODEL-100 | Text comes after the first tool call | content "Now", call A, content "and", call B | Order is kept on screen; the history is valid for each API form | wrong result, sometimes | ours |

## Bad tool calls

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-116 | A tool schema is refused by a strict provider | MCP tool with oneOf at the top, "$ref", a regex pattern, a name with a dot or 80 letters, or no "properties" | The one tool is changed to an accepted form or left out with a notice; the other tools and the session go on | crash or hang, sometimes | [codex#47161](https://github.com/openai/codex/issues/47161) |

## Tool history

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-132 | A tool result is empty | A command with no output and exit code 0; an MCP tool with content: [] | Sent as "(no output)" or similar; no empty text block and no 400 | loses data, common | [claude-code#3699](https://github.com/anthropics/claude-code/issues/3699) |
| MODEL-133 | An assistant message is empty | Cancel right after the first event, so the message has neither text nor calls; then send another message | The empty message is left out; next request 200 | loses data, common | [opencode#16220](https://github.com/anomalyco/opencode/issues/16220) |
| MODEL-134 | A tool result breaks JSON or the provider's rules | Output with NUL, invalid UTF-8 (0xFF), a lone CR and 1 MB on one line | Request body is valid UTF-8 JSON; the model sees replaced characters and a note; next request 200 | loses data, common | [claude-code#64777](https://github.com/anthropics/claude-code/issues/64777) |
| MODEL-135 | Two user messages follow each other | Interrupt, then send; or a reminder and a message; server with a strict chat template (Mistral, Gemma) | Joined into one where the provider needs turns to alternate; no 500 from the template | crash or hang, sometimes | [opencode#19840](https://github.com/anomalyco/opencode/issues/19840) |

## Reasoning

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-138 | DeepSeek refuses because reasoning is missing | Turn with reasoning_content and a tool call; send the result back to a server that answers 400 unless reasoning_content is there, also for older turns without calls | Every assistant message in a request with tools has its reasoning_content; 200 | loses data, common | [opencode#24190](https://github.com/anomalyco/opencode/issues/24190) |
| MODEL-139 | The reasoning is present but empty | Assistant message with tool_calls and reasoning_content:"" ; also a message made by another model that has none | Sent in the form the provider accepts (field present), not left out | loses data, sometimes | [opencode#24722](https://github.com/anomalyco/opencode/issues/24722) |
| MODEL-140 | Reasoning has several names | delta.reasoning, delta.reasoning_content, delta.reasoning_text, reasoning_details[], and two of them in one chunk with the same text | Shown once; sent back under the name it came with | wrong result, common | ours |
| MODEL-141 | A provider refuses the reasoning field | Server answers 400 "extra_forbidden reasoning_content" | The field is not sent to that provider; learned once for the session or set per model | crash or hang, sometimes | [crush#1590](https://github.com/charmbracelet/crush/issues/1590) |
| MODEL-142 | Signed thinking is changed before it goes back | Block with thinking "a \n", signature "S"; save, load, resume, send | Bytes of text and signature are equal; blocks are not trimmed, merged, sorted or emptied | loses data, common | [claude-code#63147](https://github.com/anthropics/claude-code/issues/63147) |
| MODEL-143 | The signature comes alone | content_block_start thinking "", signature_delta only; then redacted_thinking with data | Both blocks are kept and sent back in place; the screen shows no empty box | loses data, sometimes | [claude-code#63475](https://github.com/anthropics/claude-code/issues/63475) |
| MODEL-144 | The stream is cut between the thinking and its signature | thinking_delta 3 times, then connection closed before signature_delta | The unsigned block is not sent back; the retry works | loses data, sometimes | ours |
| MODEL-145 | Empty text between two thinking blocks is removed | thinking, text "", thinking, tool_use | The order and number of blocks that a signature covers stay the same | loses data, rare | [opencode#16748](https://github.com/anomalyco/opencode/issues/16748) |
| MODEL-146 | An encrypted reasoning item goes to a backend that can't read it | Start a session through provider A, switch to provider B or another workspace, send; server answers 400 invalid_encrypted_content | Reasoning from another provider, model or account is left out before sending; if the 400 still comes, it is dropped once and the call repeated | loses data, sometimes | [codex#53713](https://github.com/openai/codex/issues/53713) |
| MODEL-147 | A reasoning item stands without what follows it | Interrupt twice right after the reasoning item in the Responses form, then send | The lone item is removed; no 400 "without its required following item" | loses data, sometimes | [codex#5778](https://github.com/openai/codex/issues/5778) |
| MODEL-148 | Items are sent by id though nothing is stored | Send a history item with id rs_123 and store:false | Items go whole with encrypted_content and without relying on the id | loses data, sometimes | ours |
| MODEL-149 | Thinking comes inside the text | content "<think>plan</think>Answer", with the tag cut as "<thi" + "nk>" ; and content that starts in the middle with only "</think>" | Shown as thinking and not as the answer for models that do this; sent back in the form the maker wants | confusing, common | [opencode#11439](https://github.com/anomalyco/opencode/issues/11439) |
| MODEL-150 | Text about <think> is taken for thinking | The person asks what </think> means; reasoning and answer both have the literal tag, one in backticks | Nothing disappears from the answer; reasoning that came in its own field is not cut at the tag | wrong result, sometimes | [opencode#55268](https://github.com/anomalyco/opencode/issues/55268) |
| MODEL-154 | The thinking budget and the output limit disagree | Messages form with budget_tokens 32,000 and max_tokens 8,192 | Limits are made consistent before sending; no 400 | crash or hang, sometimes | [claude-code#8756](https://github.com/anthropics/claude-code/issues/8756) |
| MODEL-155 | Effort has another meaning at each provider | Effort medium for zai/glm-5.4 (low, high, max), xhigh for DeepSeek, off for a model that can't stop thinking | Mapped to an allowed value and the real value is shown; no 400 | confusing, common | ours |

## Open models and local servers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-170 | The local server cuts the prompt silently | Ollama-like server with a 4,096 token window: usage.prompt_tokens is 4,096 for a 30,000 token request | The program notices that far fewer tokens were read than sent and says how to raise the window; it doesn't go on with a model that lost its instructions | wrong result, common | [goose#1253](https://github.com/aaif-goose/goose/issues/1253) |
| MODEL-171 | The real window is smaller than the listed one | Listed 1,048,576; error "maximum context length is 262144 tokens. However, you requested 32000 output tokens…" | The number in the error is learned for this model and provider, then compaction and one retry; no repeat at 268,000 | loses data, common | [opencode#36481](https://github.com/anomalyco/opencode/issues/36481) |
| MODEL-172 | The window of a custom model is unknown | Model id my-model with no metadata from /v1/models | A careful default is used and shown as a guess; it can be set by the person; no division by 0 and no "NaN%" | wrong result, common | [claude-code#68522](https://github.com/anthropics/claude-code/issues/68522) |
| MODEL-173 | The model list is slow, empty or wrong | /v1/models hangs, gives 401, 404, [] or 5,000 rows; or rows without context_window | Start is not delayed; a model named in the config can be used anyway; bad rows are skipped | crash or hang, common | [opencode#53341](https://github.com/anomalyco/opencode/issues/53341) |
| MODEL-174 | The server is up and the model is not loaded | Error 503 "loading model", then 40 s later 200; or 404 "model not found, try pulling it" | First: waits and says so; second: no retry, message with the exact model name | crash or hang, common | ours |
| MODEL-175 | The server runs one request at a time | llama.cpp with one slot, main agent plus 8 subagents and a title call | Calls wait in line without false timeouts; the parallel limit can be set per provider and side calls don't push out the main cache | crash or hang, sometimes | ours |
| MODEL-176 | The server rejects fields it does not know | 400 for stream_options, reasoning, session_id, parallel_tool_calls, store or cache_control | Only documented fields go to a plain compatible server, or a refused field is removed once and remembered; the message names it | crash or hang, common | [opencode#20133](https://github.com/anomalyco/opencode/issues/20133) |
| MODEL-177 | A sampling value is refused or harmful | 400 "invalid temperature: only 1 is allowed for this model"; Kimi and DeepSeek with thinking on | temperature is not sent unless set by the person; set and refused gives a clear message | crash or hang, common | [platform.kimi.ai](https://platform.kimi.ai/docs/guide/use-kimi-k2-thinking-model) |
| MODEL-178 | Tool_choice is refused | 400 for tool_choice "required" or a named function while thinking is on | Structured output and forced calls have a way without it (ask, check, retry) | crash or hang, sometimes | [DeepSeek-V3#1376](https://github.com/deepseek-ai/DeepSeek-V3/issues/1376) |
| MODEL-179 | The server fails on its own model's call | HTTP 500 "error parsing tool call: raw='{\"cmd\": …'" from Ollama or a template error from llama.cpp | Retried at most N times with a changed request (for example the error told to the model), not the same bytes 10 times | money, sometimes | [ollama#17638](https://github.com/ollama/ollama/issues/17638) |
| MODEL-180 | Templates do not allow a system message in the middle | System reminder or developer role after the first message; server answers 500 "System message must be at the beginning" | Later instructions go as user text for such models | crash or hang, sometimes | ours |
| MODEL-181 | A model without tool support is chosen | 400 "does not support tools" on the first message | Said before or at the first call, with models that do; no endless retry | crash or hang, common | [opencode#1034](https://github.com/anomalyco/opencode/issues/1034) |
| MODEL-182 | The local server is killed for lack of memory while it answers | Connection reset at token 500, then connection refused for ever | After the retry limit: "the server at 127.0.0.1:11434 stopped"; the session stays | crash or hang, sometimes | ours |
| MODEL-183 | A local model has no price | usage without cost for a model on 127.0.0.1 | The list says "local" where a price would stand; such a call adds nothing to a total and doesn't make it unknown | money, common | [opencode#17223](https://github.com/anomalyco/opencode/issues/17223) |

## Token counts

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-184 | The count from the server is missing or zero | No usage chunk; or usage {"prompt_tokens":0}; or usage undefined in message_delta | An own estimate is used for the window, marked as an estimate; compaction still starts in time | loses data, common | [opencode#36387](https://github.com/anomalyco/opencode/issues/36387) |
| MODEL-185 | Usage in every chunk is added up | 500 chunks each with running usage 1…500 output tokens, the last with cost | Total is 500 and not 125,250 | money, common | ours |
| MODEL-186 | One answer is counted once per part | An answer with thinking, text and 3 calls saved as 5 records, each with the same usage | Usage is counted once per answer, live and after resume | money, sometimes | [claude-code#91775](https://github.com/anthropics/claude-code/issues/91775) |
| MODEL-187 | Cached tokens are counted twice or left out | Chat: prompt_tokens 100,000 with cached 90,000. Messages: input_tokens 10,000 with cache_read 90,000 | Both show a full window of 100,000 plus output, and the same cache share of 90% | wrong result, common | ours |
| MODEL-188 | The numbers are of an odd type | "prompt_tokens":"1200", 1200.0, -1, null, or 18446744073709551616 | Parsed or ignored; no crash; totals never become negative | crash or hang, sometimes | ours |
| MODEL-192 | The model answers with "too long" in its own words | "prompt is too long: 213462 tokens > 200000", "Range of input length should be [1, 1048576]", "Input is too long.", "exceeds the available context size", finish_reason model_context_window_exceeded, 413 | All are seen as overflow: compact once and retry once. A table of real messages is the test | loses data, common | [opencode#50574](https://github.com/anomalyco/opencode/issues/50574) |

## Prompt cache

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-216 | Claude is called without cache marks | Messages form without cache_control; 20 turns | cache_read is over 80% of the input from turn 3 on; at most 4 marks; no mark on an empty text block | money, common | ours |
| MODEL-217 | Calls of one session land on different providers | Check that session_id is on every call: main, retry, compaction; and that each subagent has its own | Present and constant for a conversation, also after resume | money, sometimes | [opencode#35402](https://github.com/anomalyco/opencode/issues/35402) |

## Changing models

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-220 | The model is changed with a history of another maker | Claude with signed thinking and tools, then /model to DeepSeek, then to GPT, then back | All four turns get 200; foreign reasoning is left out; ids and roles fit each form | loses data, common | [claude-code#63229](https://github.com/anthropics/claude-code/issues/63229) |
| MODEL-225 | Old parameters stay after the change | Effort max and thinking on, then a local model | Values are chosen again for the new model; no "does not support thinking" | crash or hang, common | [crush#2713](https://github.com/charmbracelet/crush/issues/2713) |
| MODEL-226 | The saved model is gone | Resume a session whose model answers 404 model_not_found or has deprecated_at in the past | The session opens and offers a near model; no automatic change to a dearer one | confusing, sometimes | ours |
| MODEL-227 | The model needs a higher plan | 403 model_tier_restricted in the middle of a session | Session kept, message names models the plan has; no retry | confusing, sometimes | ours |

## Images and PDFs

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-231 | Many images have a lower limit | 21 screenshots of 3,500 pixels: accepted alone, refused together (over 3,000 pixels) | All are made smaller, or old ones replaced by a note; the session goes on | loses data, sometimes | [claude-code#49537](https://github.com/anthropics/claude-code/issues/49537) |
| MODEL-237 | The image in a tool result has no place in the API form | Chat Completions: tool message can't hold an image | The image follows as a user message after all results, tied to the call; order stays valid | wrong result, common | [opencode#15728](https://github.com/anomalyco/opencode/issues/15728) |
| MODEL-238 | A PDF can't be read by the model or is too large | 300 pages, 45 MB; scanned pages without text; with a password; a model without PDF input | Text or pages are taken out locally in parts, or a clear message; the session is not broken by it | loses data, common | [claude-code#13518](https://github.com/anthropics/claude-code/issues/13518) |
| MODEL-239 | An image is sent without words | Paste an image and press Enter | No empty text block is sent; 200 | crash or hang, common | [claude-code#50010](https://github.com/anthropics/claude-code/issues/50010) |

## Retries

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-240 | Retry-After has several forms | "7" ; "Wed, 30 Dec 2026 23:59:59 GMT" ; "0" ; "-5" ; "1.5" ; "abc" ; "86400" ; missing; retry-after-ms: 1500 | Each gives the documented wait; 0 still has a small growing wait; a day is shown as a choice and not slept through silently | crash or hang, common | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3) |
| MODEL-241 | The clock is wrong and Retry-After is a date | System clock 3 hours behind, date 10 s ahead of the server's Date header | Waits 10 s: counted from the Date header | crash or hang, rare | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3) |
| MODEL-242 | Errors that can't get better are retried | 400, 401, 402, 403, 404, 413 with their Blink codes, each as the first answer | No repeat of the same bytes; one request is counted on the server | money, common | ours |
| MODEL-243 | Errors that pass are not retried | 408, 409, 429, 500, 502, 503, 504, 520, 522, 524, 529 then a good answer | The turn goes on without the person | crash or hang, common | [opencode#22448](https://github.com/anomalyco/opencode/issues/22448) |

## Money

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-267 | The price is unknown | New model without prices[] and answers without cost | Shown as unknown; a money limit refuses to start or says clearly that it can't work | money, sometimes | ours |

## Messages and Responses forms

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-327 | Usage comes in two events and is a running total | message_start input_tokens 100, output_tokens 1; message_delta output_tokens 50, then message_delta output_tokens 120 | Output is 120, not 171; input is kept from the first event | money, common | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| MODEL-328 | Content blocks arrive with their own numbers | content_block index 0 thinking, 1 text, 2 tool_use, 3 tool_use, with a delta for 3 before the stop of 2 | Each delta goes to its block; the order of the blocks stays | wrong result, sometimes | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| MODEL-329 | A tool block has empty input and no delta | content_block_start tool_use input:{} then content_block_stop, or one input_json_delta with "" | Runs with an empty object if the schema allows it; otherwise an error result | wrong result, common | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| MODEL-330 | The stop reason pause_turn is taken for the end | Messages answer with server_tool_use and stop_reason "pause_turn" | The content is sent back unchanged with the same tools and no new user text, a limited number of times | wrong result, sometimes | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons) |
| MODEL-331 | A schema failure is taken for a result | stop_reason "schema_enforcement_failed" with a tool_use block in the content | The answer is thrown away and its calls are not run | wrong result, rare | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons) |
| MODEL-332 | Text behind the tool results makes the model stop | User message with tool_result and then a reminder text block, after every tool step; the model answers with end_turn and no content | Results are sent alone where possible; an empty answer is not sent back unchanged | wrong result, sometimes | [platform.claude.com](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons) |
| MODEL-333 | Results of parallel calls are sent in separate user messages | Messages form, 3 tool_use blocks in one answer | One user message holds the 3 tool_result blocks, before any other block | loses data, common | [claude-code#1894](https://github.com/anthropics/claude-code/issues/1894) |
| MODEL-334 | A Responses item is only given whole at the end | No response.function_call_arguments.delta, only response.output_item.done with the full item; and in another run both | One call with the right arguments in both cases | wrong result, sometimes | ours |
| MODEL-335 | Response.incomplete is taken for success or for a dead connection | response.incomplete with reason max_output_tokens, then with content_filter | First: cut answer; second: refusal; cost is counted from the event; no blind retry | money, sometimes | ours |
| MODEL-336 | A name like ~vendor/model-latest changes its model during a session | The alias target changes between turn 5 and 6 | The real model is noted for each answer; a change is told, and window, price and reasoning are handled as for a model change | wrong result, rare | ours |
| MODEL-337 | Dates have two units | released: 1765000000 (seconds) and deprecated_at: 1765000000000 (milliseconds), or missing | No warning in the year 57,000 and none in 1970; the right day is shown | confusing, common | ours |
| MODEL-338 | A compressed request is refused | Body of 3 MB sent with content-encoding: gzip or zstd to the gateway | Bodies are sent uncompressed | crash or hang, sometimes | ours |
| MODEL-339 | The secret mask misses a key that is cut | Tool output or model text brings blnk_ak_ in one piece and the 48 letters in the next; also split over two lines of a wrapped terminal copy | Nothing of the key is written to disk, log or headless output; masking works on the joined text | security, sometimes | ours |
