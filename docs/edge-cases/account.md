# Edge cases of `account`

How to read this list: [edge-cases.md](../edge-cases.md).

## An agent goes wrong

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-034 | Login expires while 50 agents run | FakeModel answers 401 to all from second 30; refresh works once and gives a one-time refresh token | One refresh is made for all agents, they wait for it and go on; if it fails, all pause with one sign-in question, no work is lost | loses data, sometimes | [claude-code#37468](https://github.com/anthropics/claude-code/issues/37468) |

## Shared spending

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-183 | Credit runs out while 30 agents run | FakeModel answers 402 from the 40th request | All pause with one message and one way to add credit; no retries by 30 agents; after paying they go on where they were | money, common | [claude-code#75757](https://github.com/anthropics/claude-code/issues/75757) |

## Shared settings and company rules

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-461 | Company account and private account on one computer | Sign in with the company, resume a private session; and the other way | The rules and the paying account of the current sign-in are shown before the first call; company data does not go to the private account | security, sometimes | ours |

## CI and containers

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| AGENT-474 | 1,000 CI jobs share one key and one cache folder | 50 runs at once with the same `HOME` on a network disk | No damaged file; a disk without locks gives a line, not a hang | loses data, sometimes | ours |

## Money

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-266 | The limit of a key is taken for an empty balance | 402 key_limit_reached and workspace_budget_reached | Says who can raise it and when it starts again; no link to buy | confusing, sometimes | ours |
| MODEL-268 | Dollars and credits are mixed | usage.cost 0.04 with credits 0.53 and paid_with plan_credits; /credits gives remaining 21.8 dollars and plan_credits 74.5 | Each with its own word; never added together | money, common | ours |

## Sign-in

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-273 | The callback port is taken | Another program listens on the wanted port on 127.0.0.1, or only on [::1] | Another free port is used and sent; a listener of another user never gets the code | crash or hang, common | [codex#3927](https://github.com/openai/codex/issues/3927) |
| MODEL-274 | The browser and the program disagree on localhost | Browser opens http://localhost:PORT over ::1, the program listens on 127.0.0.1 only; and the reverse in a dev container | Both addresses are listened on; it works in both cases | crash or hang, common | [claude-code#44844](https://github.com/anthropics/claude-code/issues/44844) |
| MODEL-275 | The browser is on another machine | SSH session or container: the callback goes to the laptop's own localhost | The screen shows a way that works there (paste a key, or the ssh -L line with the right port) without waiting 120 s | crash or hang, common | [gemini-cli#1437](https://github.com/google-gemini/gemini-cli/issues/1437) |
| MODEL-276 | The address can't be copied | Terminal of 60 columns, address of 300 letters over SSH in tmux | The address copies in one piece without line breaks or box marks; also shown as a link and with a copy key | crash or hang, common | [claude-code#34555](https://github.com/anthropics/claude-code/issues/34555) |
| MODEL-277 | No browser can be opened | xdg-open missing, prints errors, blocks, or opens a text browser in the same terminal | The screen is not disturbed; the address is shown at once; the program does not hang | crash or hang, common | ours |
| MODEL-278 | The person never finishes the sign-in | Close the browser tab, or press Cancel there | Esc cancels at any time; after 120 s a message offers another try; the port is closed | crash or hang, common | ours |
| MODEL-279 | A foreign page calls the callback | GET /callback?code=evil&state=wrong from any web page, 1,000 times, and with a wrong Host header | 403; the real sign-in still works afterwards; state is compared before the code is used | security, sometimes | [rfc-editor.org](https://www.rfc-editor.org/rfc/rfc6749#section-10.12) |
| MODEL-280 | The callback comes twice | The browser loads the callback again, asks for /favicon.ico, or opens a second connection first | The code is exchanged once; the second load shows "you can close this page" | crash or hang, common | ours |
| MODEL-281 | The code exchange fails | 400 "Invalid or expired code", 403 HTML, 429, 500, and a cut connection after sending | Clear message and a new start of the whole flow; a used code is not tried again; an old working key is still there | loses data, sometimes | [opencode#18329](https://github.com/anomalyco/opencode/issues/18329) |
| MODEL-282 | A key is pasted badly | Key with a space, a line end, quotes, "Bearer ", bracketed paste marks, or a blnk_sk_ key | Cleaned; a wrong kind is named as such; the key is not shown, not in the shell history or the log | confusing, common | [claude-code#47734](https://github.com/anthropics/claude-code/issues/47734) |
| MODEL-283 | A new key is saved before it is checked | Paste a wrong key while a good one is saved | The new one is checked with GET /key first; the old one stays if it fails | loses data, sometimes | ours |
| MODEL-284 | Sign-in works and nothing can be used | GET /key right after sign-in answers "plan":"free","is_free_tier":true | Said right after the sign-in with the link to plans, not as a 403 on the first message | confusing, common | ours |
| MODEL-285 | The key ends in the middle of work | 401 key_expired or invalid_api_key on step 9 of a turn | The turn pauses, sign-in opens in place, the same step is repeated afterwards; no work is lost; no retry loop | loses data, common | [codex#2896](https://github.com/openai/codex/issues/2896) |
| MODEL-286 | A key that waits for approval is taken for a bad key | 401 credential_pending_approval | The server's message is shown; no new sign-in; "try again" is offered | confusing, sometimes | ours |
| MODEL-287 | A passing 401 throws the sign-in away | One 401 without a known code (or HTML 401 from a proxy), then 200 | The saved key is never deleted because of an answer; one more try | loses data, sometimes | [claude-code#80380](https://github.com/anthropics/claude-code/issues/80380) |
| MODEL-288 | Two programs renew one sign-in together | Any OAuth token with a refresh token that works once (MCP servers, other providers): 5 sessions renew in the same second | One renews under a file lock, the others read the new token; nobody is signed out | loses data, common | [claude-code#24317](https://github.com/anthropics/claude-code/issues/24317) |
| MODEL-289 | The new token is not saved | Refresh answered 200, then kill -9 or a full disk before saving | The new token is written (temporary file and rename) before it is used; when that fails the person is told to sign in again at once | loses data, sometimes | [codex#40267](https://github.com/openai/codex/issues/40267) |
| MODEL-290 | The clock is wrong | System clock 1 day ahead or behind with expires_at in the token | The server decides: a token is tried though it looks expired, and there is no endless renewal | crash or hang, sometimes | ours |
| MODEL-291 | Another tool writes the shared account file | The blink CLI signs in, out or changes a profile while Blink Code runs; or both write in the same moment | Read again on a 401 and when the file changes; other profiles and lines are kept; no half-written file is read | loses data, sometimes | ours |
| MODEL-292 | The account file is odd | Mode 0644, a symlink, empty, CRLF, a BOM, a second [default], a folder that can't be written, HOME unset | Read if possible, tightened to 0600 when written, the link followed; otherwise a message with the path | crash or hang, sometimes | ours |
| MODEL-293 | Sign-out while agents run | /logout with 10 calls streaming and a background job | Asks or stops them; afterwards no request with the old key goes out, also from subagents and helpers | security, sometimes | ours |
| MODEL-294 | Sign-out leaves the key usable | /logout, then call the API with the old key | The message says that the key still exists and gives the page to delete it; the local copy is gone from file, keychain and backups | security, common | ours |

## Keychain

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-295 | The keychain is locked or asks for a password | Linux Secret Service that never answers; macOS over SSH; no D-Bus | No read blocks the screen or the exit; after 2 s the file or the environment key is used, with one line that says so | crash or hang, sometimes | [codex#41031](https://github.com/openai/codex/issues/41031) |
| MODEL-296 | A long secret is cut by the store | A 5,000 letter token in the macOS security command, or over 2,560 bytes on Windows | Read back and compared after saving; falls back to a private file | loses data, sometimes | [codex#10353](https://github.com/openai/codex/issues/10353) |

## Which account pays

| ID | What is unusual | How to cause it | What must happen | Harm | Source |
|---|---|---|---|---|---|
| MODEL-297 | An environment key wins without a word | Signed in with a paid plan, BLINK_API_KEY of another workspace is set in the shell or for a cron job | The source of the key and the workspace are shown at the start, in /status and in the headless start event; both present gives one warning | money, common | [claude-code#114168](https://github.com/anthropics/claude-code/issues/114168) |
| MODEL-299 | The variable is set and empty | BLINK_API_KEY="" or " " | Treated as not set; the saved sign-in is used | crash or hang, common | ours |
| MODEL-300 | The key of one provider goes to another | Change base URL or model to another provider with only the Blink key at hand | A key is tied to its host; no request with it goes elsewhere, not even once | security, sometimes | ours |
| MODEL-302 | The person can't tell which workspace pays | Two profiles with keys of two workspaces; switch in one of two open sessions | Workspace name is shown; the other session keeps its own; the resumed session says when another workspace pays now | money, common | ours |
| MODEL-303 | A saved session goes on under another account | Session of workspace A resumed with the key of B | Told before the first call; encrypted reasoning of A is left out | security, sometimes | [codex#13724](https://github.com/openai/codex/issues/13724) |
| MODEL-340 | Another account signs in, and the old one's money still counts | `/login` from an account that pays with credits to one with money in it, in a session with a limit in dollars | The balance, the credits and the rate of the old one are forgotten and the new account is asked; `/model` shows its unit before any answer, and the next call is set aside by it | money, rare | ours |
| MODEL-341 | An answer is still on its way at that moment | `/login` to another account while an agent of the session waits for its answer | The call ends with the key it began with, and its cost counts for the new account: until the next answer `/model` may show the wrong unit, and a limit may be a little too careful or not careful enough. The next answer puts it right | confusing, rare | ours |
