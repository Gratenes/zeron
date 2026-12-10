local PAGE = "#page"
local DIALOG = 'role:dialog "Use a Claude limit reset?"'

local function settle(app: any)
	app:frames(30)
end

local function open(): any
	local app = mount("claude_resets_fixture.luau")
	app:resize(900, 800)
	settle(app)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function dialog_open(app: any): boolean
	local line = app:tree():match('[^\n]*dialog "Use a Claude limit reset%?"[^\n]*')
	return line ~= nil and line:find(" hidden", 1, true) == nil
end

local function calls(app: any): string
	return (app:state("claude_resets_calls") :: any) or ""
end

local function radios(app: any): { string }
	local out = {}
	for line in app:tree(DIALOG):gmatch("[^\n]+") do
		local label = line:match(' radio "([^"]+)"')
		if label then
			table.insert(out, label)
		end
	end
	return out
end

test("Claude limit resets: an account lists its resets and offers Use a reset before any limit", function()
	local app = open()
	expect(shows(app, PAGE, "2 resets banked")).to_be(true)
	expect(shows(app, PAGE, "Free from Anthropic. Each one is kept until it expires.")).to_be(true)
	-- (Not at a limit: Claude's can be used anyway.)
	expect(app:has(`{PAGE} >> role:button "Use a reset"`)).to_be(true)
end)

test("Claude limit resets: the dialog says it's Claude's, lists each soonest first with what it refills, and uses the chosen one", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Use a reset"`)
	settle(app)
	expect(dialog_open(app)).to_be(true)
	expect(shows(app, DIALOG, "It refills the limits for george@example.com now.")).to_be(true)
	local list = radios(app)
	expect(#list).to_be(2)
	expect(list[1]:find("One full limit reset (November 2026)", 1, true) ~= nil).to_be(true)
	expect(list[1]:find("expires", 1, true) ~= nil).to_be(true)
	expect(list[1]:find("(soone", 1, true) ~= nil).to_be(true)
	expect(list[2]:find("One Fable reset", 1, true) ~= nil).to_be(true)
	expect(shows(app, DIALOG, "Refills the 5-hour and weekly limits")).to_be(true)
	expect(shows(app, DIALOG, "Refills the 5-hour limit and gives back what Fable used")).to_be(true)
	-- Nothing is used until it's confirmed.
	expect(calls(app)).to_be("")
	app:click(`{DIALOG} >> role:button "Use reset"`)
	settle(app)
	expect(calls(app)).to_be("use_reset:cl1:full-reset-2611")
	expect(shows(app, PAGE, "Using a reset…")).to_be(true)
	app:command("claude_resets.answer")
	settle(app)
	expect(shows(app, PAGE, "1 reset banked")).to_be(true)
end)

test("Claude limit resets: a reset Claude hasn't confirmed says trying again won't use two", function()
	local app = open()
	app:set_state("claude_resets_next", "failed:unconfirmed")
	app:click(`{PAGE} >> role:button "Use a reset"`)
	settle(app)
	app:click(`{DIALOG} >> role:button "Use reset"`)
	settle(app)
	app:command("claude_resets.answer")
	settle(app)
	expect(shows(app, PAGE, "Couldn't use the reset")).to_be(true)
	expect(shows(app, PAGE, "Claude hasn't shown it used yet. Check again in a moment")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Try again"`)).to_be(true)
	-- A plain failure is Claude's, not Codex's.
	app:set_state("claude_resets_next", "failed:failed")
	app:click(`{PAGE} >> role:button "Try again"`)
	settle(app)
	app:click(`{DIALOG} >> role:button "Use reset"`)
	settle(app)
	app:command("claude_resets.answer")
	settle(app)
	expect(shows(app, PAGE, "Claude didn't confirm it. Trying again won't use two.")).to_be(true)
	expect(shows(app, PAGE, "Codex")).to_be(false)
end)

test("Claude limit resets: a login offered them only on claude.ai says so and opens claude.ai's usage page", function()
	local app = open()
	expect(shows(app, PAGE, "Limit resets are on claude.ai")).to_be(true)
	app:click(`{PAGE} >> role:button "Open claude.ai"`)
	settle(app)
	expect(calls(app)).to_be("open:https://claude.ai/settings/usage")
end)

test("Claude limit resets: a chat's Use a usage reset opens that account's dialog", function()
	local app = open()
	expect(dialog_open(app)).to_be(false)
	app:command("claude_resets.ask")
	settle(app)
	expect(dialog_open(app)).to_be(true)
	expect(calls(app)).to_be("")
end)
