-- Settings → Providers with two Claude accounts: one with limit resets to use
-- (a full reset expiring first, a Fable one later), one whose resets
-- Anthropic offers only on claude.ai. Engine calls and links are stubbed:
-- `claude_resets_calls` says what was asked.
ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
ds.PrivateText.hidden:set(false)
require("./settings_stub")
local agents = require("@account/agents")
local registry = require("@account/registry") :: any
registry.load = function() end
local Links = require("@ds/links") :: any
local providers = require("@app/screens/settings/providers")

local now = os.time()

local function fresh(): any
	return {
		id = "cl1",
		email = "george@example.com",
		plan = "Team",
		session = 0.57,
		week = 0.57,
		active = true,
		session_resets = now + 3 * 3600,
		week_resets = now + 4 * 86400,
		banked = 2,
		reset_vendor = "claude",
		resets = {
			{ id = "full-reset-2611", title = "One full limit reset (November 2026)", refills = "week", expires = now + 18 * 3600 },
			{ id = "launch-2610-fable", title = "One Fable reset", refills = "fable", expires = now + 89 * 86400 },
		},
	}
end

local george = fresh()
local elsewhere = {
	id = "cl2",
	email = "emma@example.com",
	plan = "Team",
	session = 0.2,
	week = 0.86,
	active = false,
	reset_vendor = "claude",
	resets_elsewhere = true,
}

local function publish()
	local accounts = {}
	for _, acc in { george, elsewhere } do
		local one = table.clone(acc)
		if acc.resets then
			one.resets = table.clone(acc.resets)
		end
		table.insert(accounts, one)
	end
	agents.now:set({
		state = "ready",
		list = {
			{
				id = "claude-code",
				name = "Claude Code",
				mark = "claude",
				installed = true,
				can_install = true,
				enabled = true,
				version = "2.1.341",
				installing = false,
				login = "idle",
				accounts = accounts,
			},
		},
	} :: any)
end

local said: { string } = {}
local calls = ui.state("claude_resets_calls", "")
local next_word = ui.state("claude_resets_next", "reset")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local stub = agents :: any
stub.load = function() end
stub.target = function() end
stub.use_reset = function(account: string, grant: string)
	note(`use_reset:{account}:{grant}`)
	george.reset = { state = "using" }
	publish()
end
stub.dismiss_reset = function(account: string)
	note(`dismiss_reset:{account}`)
	george.reset = nil
	publish()
end
Links.take = function(url: string): boolean
	note(`open:{url}`)
	return true
end

ui.command {
	id = "claude_resets.answer",
	title = "The engine answers: claude_resets_next (reset, gone or failed:<why>)",
	run = function()
		local word = next_word:peek()
		local why = string.match(word, "^failed:(.+)$")
		if why then
			george.reset = { state = "failed", why = why }
		elseif word == "reset" then
			george.session, george.week = 0, 0
			table.remove(george.resets, 1)
			george.banked -= 1
			george.reset = { state = "reset" }
		else
			george.reset = { state = word }
		end
		publish()
	end,
}
ui.command {
	id = "claude_resets.ask",
	title = "A chat asks to use a usage reset of cl1",
	run = function()
		agents.reset_ask:set("cl1")
	end,
}

publish()

return ui.scroll {
	id = "page",
	w_full = true,
	h_full = true,
	bg = "$zeron.window",
	ui.column { w_full = true, px = "$space.6", py = "$space.6", providers.view() },
}
