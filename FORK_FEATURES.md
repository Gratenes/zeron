# Fork features

Generated from `scripts/fork-features/registry.toml` by
`scripts/fork-features/check.py --md`. Edit the registry, not this file.

pc-combined is upstream `main` plus the features below. Upstream merges
(#1499 deleting `crates/ui`, the 0.3.8/0.3.9 composer refactor) have dropped or
broken fork features without a conflict, so the fork now guards them:

- **The registry** (this table): every feature, who knows it, the branch that
  carries it alone, its commits, and what fails if it goes.
- **`scripts/fork-features/check.py`**: markers (a call site, an RPC method, a
  setting key, a test's own name that must still be in the tree), the zgx pin,
  the Luau/cargo tests named here, and *survival* (how many of each feature's
  commit lines are still in the tree, against a recorded floor).
- **A patch queue, in the registry**: each feature keeps its own branch
  (`branch` below), and `check.py --risk` merges each one onto the new main with
  `git merge-tree` (nothing touched), so a conflict is named per feature before
  `pc-combined` is merged.

## The procedure

Merging main into pc-combined (whoever does it):

1. `git fetch origin && scripts/fork-features/check.py --risk`: the features
   whose files main changed or deleted, and the ones that would conflict.
2. `git merge origin/main`; resolve; for each conflicted or "DELETED upstream"
   feature, read its commits (`git log --oneline -- <file>`) and keep or port it.
3. `scripts/fork-features/check.py --survival --tests`: markers, pin, the Luau
   tests, and the survival floors. A failure is a feature the merge dropped or
   broke: restore it (or ask its owner chat), don't edit the registry to pass.
   Changing a marker, status or floor is a decision: say why in the commit and
   tell the owner.
4. Commit the merge. Then, before every build:

   `scripts/fork-features/check.py --gate --tests` (add `--rust` when the build
   is for the engine or the zgx app and there's time: it compiles)

   It fetches, fails if HEAD is behind `origin/main` (the standing rule: don't
   build), and fails on any feature gone. Don't stage a build that fails it.

Adding a feature (new fork commit, new fork branch): add a `[[feature]]` to the
registry in the same commit, with markers that only exist while it's wired in
and at least one test; run `check.py --bless` for its survival floor; run
`check.py --md`.

When upstream ships its own version of a fork feature: set `status =
"superseded"` with `why`, keep a marker on the upstream behaviour, and drop the
fork commits' survival floor (`--bless`).

## Features

| id | feature | owner chat | branch | commits | tests |
|---|---|---|---|---|---|
| `taskbar-badge` | The app icon's badge counts the chats waiting for you; Settings → Notifications has the switch and what it counts | Zeron Management (8a6897a4), built by 1f88cdc9 | `zgx/taskbar-badge-setting` | `f2c168ab0`, `acf9d27fc`, `be434f5bf` | cargo `zeron-zgx taskbar_badge_tests` |
| `taskbar-badge-linux` | Linux: the app names its desktop file (zeron.desktop), so a dock finds the entry that shows the badge | Zeron Management (8a6897a4) | `zgx/taskbar-badge` | `f19f5468e` | markers only |
| `zgx-pin` | The zgx pin is the Gratenes/zgx fork rev with the Windows badge DPI fix, hidden-window focus, terminal block elements and the self-clearing panic banner | Zeron Management (8a6897a4), built by 1f88cdc9 |  | `f60801034`, `995785670`, `8c68553fa` | markers only |
| `chat-account-picker` | A chat chooses its own Claude account in the composer's Account row ('This chat: <account>'); PinChatAccount over RPC | 553be3e3 | `claude-zgx-chat-account-picker` | `8e126da92`, `3c79e0dc1` | luau `a chat's pin is asked after`<br>luau `choosing an account pins this chat`<br>luau `choosing Automatic takes the pin back`<br>luau `a chat on automatic reads`<br>luau `a chat on automatic still shows the usage`<br>luau `a login that needs signing in again is shown signed out`<br>luau `no pin said for the chat`<br>luau `a chat on a Cloud machine chooses among`<br>cargo `zeron-zgx a_chats_account_pin_reads`<br>cargo `zeron-engine a_persons_choice_pins_the_chat` |
| `pin-fallback` | A chat pinned to a login that needs signing in moves to a working account instead of failing; the login folders keep each pin | 553be3e3 | `claude-pin-fallback` | `046abf8d5`, `f0d5d981e`, `e943975c8`, `ee44a6547` … | cargo `zeron-engine needs_signin`<br>cargo `zeron-engine a_chat_pinned_to_a_spent_login`<br>cargo `zeron-engine a_run_refused_its_login` |
| `claude-identity-guard` | A chat's CLI stamping its account over ~/.claude.json is not a login switch: the identity stands with its tokens, a login two saved accounts hold is saved into neither, and the live login's folder goes only when the token is its own | 553be3e3 |  | `4af52cdf9` | cargo `zeron-engine identity::tests` |
| `providers-signed-out` | Settings → Providers marks a login that needs signing in as Signed out, dates its meters, and offers Sign in again (no switch) | 6d0212ed | `zgx-signed-out-dead-logins` | `ae2208beb`, `c1dc7b4db` | luau `a dead login is marked signed out`<br>luau `its Sign in again starts the agent's sign-in`<br>luau `its menu signs in again and offers no switch`<br>luau `a healthy saved login still offers its switch`<br>luau `login per provider it signs in`<br>cargo `zeron-zgx a_login_that_needs_signing_in_says_so_and_dates_its_meters` |
| `usage-meters-ratelimit` | Account usage meters: a rate-limited usage check says so (not 'out of quota'), kept meters are dated 'Usage as of …', the probe stops hammering a rate limit | 6d0212ed | `account-usage-rate-limit-pr` | `33c2cad2b`, `5653efb08` | luau `meters a failed re-check left are dated`<br>luau `says how old its figures are`<br>cargo `zeron-engine claude_rate_limit`<br>cargo `zeron-engine healthy_claude`<br>cargo `zeron-engine a_healthy_claude_reading`<br>cargo `zeron-zgx kept_meters_are_dated` |
| `send-run-signin` | A sign-in failure at run start offers the Log in button; a refused login relaunches the run once | 553be3e3 |  | `c1dc7b4db`, `13bf085b4`, `34a715042` | cargo `zeron-engine a_refused_` |
| `claude-rotation` | claude-rotation plugin: Claude chats rotate over the saved accounts with headroom (plugins-dev) | 553be3e3 (owns ~/.zeron-v2/plugins/claude-rotation: never touch it) |  | `3bd8e6cfd`, `ac8c29576` | markers only |
| `claude-200k` | The 200K Claude context window really limits the window (CLAUDE_CODE_DISABLE_1M_CONTEXT) | Zeron Management (8a6897a4) |  | `1936db2d6`, `64b7d1d74` | markers only |
| `composer-press` | Composer: a press on the draft keeps its own caret and selection (double-click selects a word); a press on the pill's hairline gives the draft the keys | Zeron Management (8a6897a4) | `fix/composer-double-click` | `4ef07a790`, `d4655b115` | luau `a click in the draft puts the caret there`<br>luau `a press anywhere under the draft's line` |
| `same-title-location` | Sidebar: chats that share a title say where they run | Zeron Management (8a6897a4) | `zgx/same-title-location` | `2d453fa93`, `44e2c17a9` | luau `same title:` |
| `activity-working` | Activity: a chat that is working stays in the list (the Working shelf; the default is on) | Zeron Management (8a6897a4) | `zgx/activity-working-visible` | `92fec5472`, `44e2c17a9` | luau `Activity: a chat that starts working folds into Working`<br>luau `Activity: Fold working chats into Working` |
| `sidebar-unreachable` | Sidebar: a chat whose device is offline wears a wifi-off glyph; a row's corner has one fixed width; side chats nest and fold | Zeron Management (8a6897a4) |  | `7f2ce9d6c`, `b747292c7`, `7edec9cd6`, `ed3e6c2ff` … | luau `every chat of an offline device says so`<br>luau `a row's unreachable glyph is left of its side chats' chevron`<br>luau `past its first five` |
| `terminal-gui-bridge` | zgx on Windows: a GUI exe's terminal tabs get a console for their bridge | Zeron Management (8a6897a4) | `zgx-terminal-gui-console` | `5b991f902` | cargo `zeron-zgx a_gui_exes_bridge_runs_under_cmd` |
| `terminal-warn-logs` | Terminal: stream and link failures are logged at warn, so a blank remote terminal leaves a trace **(SUPERSEDED: The panel.rs half (the SubscribeTerminal retry log) went with crates/ui (#1499): zgx's bridge (apps/zgx/src/terminal.rs) has no retry loop to log. The term-link half, where the failures are, stays.)** | Zeron Management (8a6897a4) | `terminal-failures-warn` | `3cf46a8ab` | markers only |
| `windows-zgx` | zgx on Windows: caption buttons in Zeron's ink, rounded corner kept maximized, mouse side buttons step the route history, microphones by friendly name, the engine's app-binary spawn, dev port override | Zeron Management (8a6897a4), built by 1f88cdc9 |  | `d507ed162`, `bd757db62`, `8823f2bf8`, `0ec695c77` … | markers only |
| `zeron-v2-template` | The zeron-v2 template (Zeron's v2 look) and its blessed base hashes: a v3 ds/screens change must be re-blessed there | Zeron Management (8a6897a4) |  | `0d52d32b6`, `a0f7d5a91`, `c43819b23` | markers only |
| `plugin-device-review` | Plugins: another of your verified devices may review and allow a plugin here (bound to that device, once); a declined plugin can be reviewed again | Zeron Management (8a6897a4) |  | `db04e8e91`, `238826b48`, `f43003adb`, `cb1a3ab60` … | markers only |
| `zgx-small-fixes` | zgx: a reply's table shares its width by its columns; the mention launcher says when its list couldn't be had; a plugin window reload that timed out is retried | Zeron Management (8a6897a4) |  | `abeb3b9bd`, `535fdeb43`, `2fa8e0c45` | markers only |
| `stall-watchdog` | Engine: stall watchdog, run logging, and the ListRuns status RPC | bd5f93ab | `engine-stall-watchdog` | `9db9af77e` | markers only |
| `stall-watchdog-credential` | Stall watchdog: local runs are judged too (not only Cloud), one agent per chat, automatic updates never hold new runs, staged run starts | bd5f93ab | `stall-watchdog-credential` | `391264fd5` | cargo `zeron-engine sessions::watchdog` |
| `agent-login-logs` | Agent sign-in is logged at INFO: start (with whether a URL and callback came back), a poll's changes, a failure to start or poll, and cancel | Zeron Management (8a6897a4) | `engine-agent-login-logs` | `84cbc22cc` | cargo `zeron-engine sign_in_poll_logging` |
| `zgx-onboarding-no-username` | Setup finishes on an edge without usernames (a self-hosted one answering /username with 404 skips the username and card steps), and a local engine follows a sign-in | Zeron Management (8a6897a4) | `zgx-onboarding-no-username` | `983a071c9` | luau `setup goes through its steps in order` |
| `antigravity-stops-when-idle` | A parked Antigravity adapter pair (a ~920 MB image plus localharness_external) is stopped after the short idle window, not 30 minutes; the other ACP agents keep the long window | Zeron Management (8a6897a4) | `antigravity-stops-when-idle` | `53fadb604` | markers only |
| `phone-tools` | Agents can use a phone: PhoneCall, phone_* MCP tools (SMS/RCS/MMS read+send+react+attachments+queue, unlock, files, install/grant/force-stop/settings, Shizuku probe, voicemails) | 895d268e | `phone-tools-engine` | `e4fe968f6`, `047fd198a`, `249155d78`, `f536689bc` … | cargo `zeron-mcp phone` |
| `device-files` | Device files: list, stat and copy between the account's devices over the relay, a phone's folders included (agents get device_files_list, device_file_stat, device_file_copy, device_file_copy_status) | 895d268e | `device-files-phone` | `e6a1a0215`, `fc0faab7e`, `5a38a6a77`, `dbe5955d3` … | markers only |
| `scheduled-messages` | schedule_message, list_schedules, cancel_schedule; repeats (cron with a timezone, every_seconds, until, max_runs); a one-minute floor, no daily cap | Zeron Management (8a6897a4) | `zeron/scheduled-messages` | `2abe55103`, `a46745c5c`, `c80d0ff5e` | markers only |
| `mcp-model-options` | MCP: list_models returns each model's options; create_chat and create_chats accept them | Zeron Management (8a6897a4) | `mcp-model-options` | `ed8639927`, `e9e97f85f` | markers only |
| `mcp-ambiguous-title` | MCP: a chat key that matches several chats says which chat is which | Zeron Management (8a6897a4) | `mcp/ambiguous-chat-title` | `744e7dd6a` | markers only |
| `zgx-windows-tray` | zgx on Windows: closing the window keeps Zeron in the notification area (tray icon, Reopen, a close-to-tray setting); a non-beta build is one Zeron a session too (sh.zeron.zgx) | zgx tabs + multi-window + Windows tray (cf305aba) | `zgx-windows-tray` | `d1832edfe`, `4b51af414`, `573df5444` | markers only |
| `zgx-chat-tabs` | zgx: many chat tabs on the top bar (preview tab, kept tabs, Ctrl+T, reopen closed tab), in Zeron v2 too | zgx tabs + multi-window + Windows tray (cf305aba) | `zgx-chat-tabs` | `6d4ba37b6` | cargo `zeron-zgx zeron_v2_has_the_top_bar_tabs` |
| `zgx-chat-windows` | zgx: chats in OS windows of their own, each with its tabs (Move to/Open in New Window, tab drag-out tear-off, drag back to merge, kept across launches), in Zeron v2 too | zgx multi-window: tabs + drag-out windows (834fb4c7) | `zgx-tabs-windows` | `4f945de53` | luau `Move to New Window`<br>luau `a window's tab`<br>luau `a window closed by the person`<br>cargo `zeron-zgx zeron_v2_opens_a_chat_in_a_window_of_its_own`<br>cargo `zeron-zgx chat_windows` |
| `phone-sms-queue-cancel` | phone_sms_queue: a `cancel` boolean next to `id`; failed or expired texts are not to be resent (crates part of android-mine c5baa43e7) | 895d268e | `android-mine` |  | cargo `zeron-mcp phone` |
| `zgx-load-budget` | zgx: a window's scripts get a 5 s load budget, not zgx's 500 ms (blank window on slower laptops, zeronsh/zeron#1472; upstream has it since #1655, now as script_limits at 30 s from #1705; our test asserts the floor) | Zeron Management (8a6897a4) | `zgx-load-budget` |  | cargo `zeron-zgx a_window_s_load_budget_is_five_seconds` |
| `zgx-borrowed-engine-signin` | zgx: a borrowed engine with a binary this app can start again is restarted on a sign-in (the laptop's baked engine), and a skipped restart is logged | Zeron Management (8a6897a4) | `zgx-borrowed-engine-follows-signin` | `cbdce4eea` | cargo `zeron-zgx a_development_build_refuses_the_production_engine` |
| `claude-wiped-login-reseed` | Claude logins: a folder the CLI wiped (empty tokens, or unparsable) is seeded again from the saved slot before a run, keeping its other keys; a login it holds is never replaced | Zeron Management (8a6897a4) | `claude-wiped-login-reseed` | `ae1834f98` | cargo `zeron-engine a_folder_the_cli_wiped_is_seeded_again_from_the_slot_before_a_run` |
| `claude-identity-refresh-gap` | Claude logins: a stamp in ~/.claude.json never wins over the live token's real owner (a new pair whose claim isn't its account is settled by the profile endpoint; unconfirmed attributions never retire a login folder or overwrite another slot's login) | Zeron Management (8a6897a4) | `claude-identity-refresh-gap` | `7299d3035` | cargo `zeron-engine the_live_logins_own_refresh_under_another_accounts_stamp_stays_its_own` |
| `cli-shim-path-first` | harness: the zeron CLI shim dir goes ahead of the harness executable's dir on an agent's PATH, so a stale ~/.local/bin/zeron cannot shadow the managed shim | Zeron Management (8a6897a4) | `fix/cli-shim-path-first` | `39b1970cb` | cargo `zeron-harness zeron_cli_shim_dir_precedes_the_harness_executable_dir` |
| `claude-limit-reply-beats-usage` | Rotation: a limit reply always beats the usage numbers; a signed-out account is never picked; the blocked turn is retried once on another account; foreign logins are quarantined; a pin to a full account is passed over until it resets | Zeron Management (8a6897a4) | `claude-limit-reply-beats-usage` | `429e3ab79` | cargo `zeron-engine a_limit_reply_beats_stale_and_fresher_usage_numbers_and_moves_the_chat`<br>cargo `zeron-engine a_signed_out_account_is_never_the_next_pick_until_it_is_signed_in_again`<br>cargo `zeron-engine a_pin_to_an_account_a_limit_reply_reported_full_is_passed_over_until_it_resets` |
| `claude-limit-relaunch-new-account` | Rotation: a limit retry reassigns the chat to a new account first and never relaunches on the full live login; duplicate login slots are quarantined on the spot | Zeron Management (8a6897a4) | `claude-limit-relaunch-new-account` | `be3244ea3` | cargo `zeron-engine a_retry_after_the_live_logins_limit_runs_on_another_accounts_own_login` |
| `claude-limit-retry-verified` | Rotation: a limit is recorded on the account the run was on, and the credential follows prepare; a retry checks the next account's rate-limit headers first and walks down the list, skipping accounts that turn out full | Zeron Management (8a6897a4) | `claude-limit-retry-verified` | `9e0ac5a71` | cargo `zeron-engine a_retry_skips_a_next_account_whose_stale_numbers_hid_that_it_is_full`<br>cargo `zeron-engine rate_limit_headers_say_which_window_is_full_and_when_it_resets`<br>cargo `zeron-engine a_taken_back_pin_runs_and_is_recorded_on_the_same_rotated_account` |
| `claude-quarantine-needs-proof` | Claude logins: a stamp never makes a saved login the live one (the live check goes by the secret, not the identity file's claim), and a slot is quarantined as the live login under another name only on proof (it holds the live refresh token) | Zeron Management (8a6897a4) | `claude-quarantine-needs-proof` | `13bc20a81` | cargo `zeron-engine a_slot_whose_account_merely_stamped_the_identity_file_is_not_the_live_login` |
| `claude-foreign-verdict-recheck` | Claude logins: a 'holds another account's login' verdict applies only while ownerChecked is the slot's current credentials hash, and a standing verdict is asked of the profile endpoint again hourly once retryAt is over | Zeron Management (8a6897a4) | `claude-foreign-verdict-recheck` | `9e9019f1a` | cargo `zeron-engine a_foreign_verdict_applies_only_to_the_login_it_judged_and_is_checked_again` |
| `claude-no-dead-live-fallback` | Rotation: with every account full, never fall back to a dead (refused/signed-out) live login but to the signed-in account that frees up soonest; a completed turn or 'allowed' headers clear an account's limit mark and stale probe readings; ClearAccountLimit RPC | Zeron Management (8a6897a4) | `claude-no-dead-live-fallback` | `35e15b291` | cargo `zeron-engine every_account_full_never_falls_back_to_a_dead_live_login`<br>cargo `zeron-engine a_real_reply_with_room_beats_stale_full_usage_numbers`<br>cargo `zeron-engine a_cleared_limit_is_picked_again_at_once`<br>cargo `zeron-engine a_persons_pin_is_not_passed_over_for_usage_numbers_alone` |
| `inline-video` | Inline video: show_video keeps an MP4/MOV/WebM (≤100 MB) in the chat with an ffmpeg poster, probe, faststart and optional 720p transcode; viewers stream it in ≤256 KiB ReadChatVideoRange calls (zgx paces them like attachment reads), and bulk read replies take a low-priority lane on the host socket; zgx opens it in the system player (Android plays it inline on android-mine) | Inline video (fork-only) (267d08fe) | `inline-video-pc` | `b79b33780`, `02912356b`, `c3a3f2dc7`, `0822e8e84` | luau `a shown video`<br>cargo `zeron-engine shown_video`<br>cargo `zeron-mcp show_video_hands_the_engine_an_absolute_path`<br>cargo `zeron-zgx video_fetch`<br>cargo `zeron-rpc bulk` |
| `claude-mcp-needs-auth-notice` | Claude MCP: a server logged in only in the person's own ~/.claude store but needing auth in a saved account's store is said in the chat (non-fatal), pointing at Zeron's shared MCP servers | Zeron Management (8a6897a4) | `claude-mcp-needs-auth-notice` | `5014ea6e2` | cargo `zeron-harness an_mcp_server_logged_in_only_elsewhere_is_said_when_it_needs_auth`<br>cargo `zeron-harness mcp_store_gaps_are_servers_logged_in_in_the_own_store_only` |
| `mcp-oauth-offline-access` | MCP sign-in asks for offline_access whenever the authorization server offers it (discovered, stored or asked-for scopes) and DCR registers its scopes, so OAuth MCP servers like Tripo (Ory Hydra) get a refresh token and stay signed in | Zeron Management (8a6897a4) | `mcp-oauth-offline-access` | `8787ec116`, `0a2202575` | cargo `zeron-engine a_stored_scope_list_without_offline_access_is_mended_at_sign_in`<br>cargo `zeron-engine discovered_scopes_adds_offline_access_the_server_offers`<br>cargo `zeron-engine dynamic_registration_names_the_scopes_it_will_ask_for` |
