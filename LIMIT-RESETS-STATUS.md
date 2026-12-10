# Claude limit resets: parked

Branch `fork/claude-limit-resets` (ec06a464b engine, 9f5060061 zgx, e0f62ffd5
registry), based on pc-combined 8c9826f7a. Parked on 2026-12-10 until Anthropic
offers limit resets in Claude Code itself. Not merged into pc-combined, not
installed, no PR.

## Why it's parked

Over OAuth, the login Zeron uses, `GET api.anthropic.com/api/oauth/usage?cedar_ember=1&skip_spend=1`
answers `cedar_ember: {eligible: false, ineligible_reason: "surface", grants: []}`
for every account. Anthropic's help article
https://support.claude.com/en/articles/17007452 says the button "isn't currently
available in Claude Code". So today the branch only shows "Limit resets are on
claude.ai". It starts listing resets on its own once the server says
`eligible: true`.

## Not confirmed yet

Both values sit behind one constant each in `crates/engine/src/agent_accounts.rs`:

- `CLAUDE_RESET_LIMITS_URL` =
  `https://api.anthropic.com/api/oauth/organizations/{org}/reset_rate_limits`.
  The claude.ai web path `claude.ai/api/organizations/{org}/reset_rate_limits`
  is confirmed: a GET there answered 405 with `Allow: POST`. The OAuth-host
  path is inferred from Claude Code 2.1.341 (it claims with "the OAuth
  organization"). No request has been made to it.
- `CLAUDE_RESET_BODY_KEYS` = `grant_id` / `request_id`. Inferred from the CLI's
  error codes (`grant_id_required`) and its saved unsettled claim request id.

## How to verify once the CLI's `/limit-reset` goes live

Nothing here spends a reset unless a step says so.

1. **Is the surface open?** Use a saved account's token server side (never
   print it; the files are `~/.zeron-v2/agent-accounts/claude-code/*.json`,
   `.credentials.claudeAiOauth.accessToken`):
   `GET https://api.anthropic.com/api/oauth/usage?cedar_ember=1&skip_spend=1`
   with headers `Authorization: Bearer …` and `anthropic-beta: oauth-2025-04-20`.
   Expect `cedar_ember.eligible: true` with `grants[]`. The usage endpoint
   rate-limits all of one user's accounts together, so ask once per account.
2. **Read the new CLI.** Download its native build (`npm pack @anthropic-ai/claude-code-linux-x64@<ver>`,
   then `strings`). Look near `reset_rate_limits`, `cedar-ember] claim` and
   `grant_id` for a full URL or path pieces (`/api/oauth/organizations/`) and
   for the body keys. The JS is compiled to bytecode, so expect a string pool,
   not source code.
3. **Check the URL without claiming.** Send a GET (never a POST) to the
   candidate URL with the OAuth bearer. `405` with `Allow: POST` means the route
   exists. `404` means the path is wrong: try the other candidates the CLI's
   strings suggest.
4. **Check the body keys.** Pick one of:
   - *No reset spent, but it is a POST to the claim endpoint, so ask the user
     first:* POST `{"grant_id": "zz-no-such-grant", "request_id": "<uuid>"}`.
     `unknown_grant` / `no_grant` means the keys are right. `grant_id_required`
     (or a validation error naming another key) means they're wrong.
   - *Spends a reset, so only with the user's explicit yes, on a grant they
     chose:* run the real `claude` → `/limit-reset` through a logging proxy
     (for example mitmproxy, with `HTTPS_PROXY` and `NODE_EXTRA_CA_CERTS`
     pointing at its CA) and read the request's URL, headers and body.
5. **Update and test.** Change the two constants if needed, then:
   - `cargo test -p zeron-engine --lib -- claude_limit claude_reset`
   - `cd apps/zgx && cargo test --bin zeron-zgx -- claude_ a_limit_reached_line`
   - `scripts/fork-features/check.py --gate --tests`
6. **Bring it forward.** Merge or rebase onto the current pc-combined. Re-bless
   the zeron-v2 template's `.base.json` hashes if `screens/chat/composer.luau`
   or `lane_tab.luau` moved again (DefaultHasher of the file bytes, as
   `apps/zgx/src/plugins/live.rs::hash`). Then hand it to Management for a
   build.

## Known failures on the base, not from this branch

These also fail on 8c9826f7a:

- engine: `pins::tests::custom_claude_endpoint_follows_the_selected_key`
- Luau:
  - chat_actions "an @ pick goes out as Zeron's file mention"
  - chat_actions "a command of five lines…"
  - mention_launcher "Tab and Shift+Tab…"
  - mention_launcher "a click on the launcher's blank room…"
  - settings_archived "thousands archived…"
