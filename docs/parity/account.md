# account parity ledger

Owner crate: `account`. A row is `done` only when its named end-to-end test exists and passes in CI. Empty test cells are intentional until that test exists.

| ID | Feature in one sentence | A proving test must see | Source ids | Tier | Owner crate | State | Test | Decision |
|---|---|---|---|---|---|---|---|---|
| F-0009 | Blink Code Account sign in: Browser sign-in; `--blink-account` (default), `--console`, `--sso`, `--email <e>` prefill | Run it with a stub OAuth server: credentials are stored and `auth status` exits 0 / `printenv KEY \| Blink Code login --with-api-key` stores the key and prints no secret. | [CC-010](https://code.claude.com/docs/en/cli-reference), [CX-027](https://learn.chatgpt.com/docs/auth) | core | account | missing |  |  |
| F-0010 | Blink Code Account sign out: Deletes stored credentials | After it, `auth status` exits 1 | [CC-011](https://code.claude.com/docs/en/cli-reference) | core | account | missing |  |  |
| F-0011 | Blink Code Account status: JSON by default, `--text` for people; fields `authMethod` (`none`, `blinkcode.ai`, `oauth_token`, `api_key`, `api_key_helper`, `third_party`), `configDirectory`, `loginExpiresAt`; exit 0 signed in, 1 not | Set only an API key: JSON has `authMethod: "api_key"` and exit code 0 / Status exits 0 before logout and non-zero after it. | [CC-012](https://code.claude.com/docs/en/cli-reference), [CX-028](https://learn.chatgpt.com/docs/developer-commands) | core | account | missing |  |  |
