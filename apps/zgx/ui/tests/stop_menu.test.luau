local THIS, ALL = 'menuitem "Stop this chat"', 'menuitem "Stop everything"'
local ARROW = 'role:button "More ways to stop"'

local function settle(app: any)
	app:frames(30)
end

local function shown(app: any, what: string): boolean
	for line in app:tree():gmatch("[^\n]+") do
		if line:find(what, 1, true) and not line:find(" hidden", 1, true) then
			return true
		end
	end
	return false
end

local function started(also: { string }?): any
	local app = mount("stop_fixture.luau")
	app:resize(900, 700)
	app:command("go_s1")
	settle(app)
	app:command("able")
	for _, c in also or {} do
		app:command(c)
	end
	app:command("start_reply")
	settle(app)
	return app
end

test("Stop: the square stops this chat only, and the arrow offers both stops", function()
	local app = started({ "seven_side_chats" })
	expect(shown(app, THIS)).to_be(false)
	app:click('role:button "Stop"')
	settle(app)
	expect(app:state("calls")).to_contain("interrupt:s1")
	expect(app:state("stop_calls")).to_be("")
	app:click(ARROW)
	settle(app)
	expect(shown(app, THIS)).to_be(true)
	expect(shown(app, "7 side chats keep going")).to_be(true)
	expect(shown(app, ALL)).to_be(true)
	expect(shown(app, "This chat and its 7 side chats")).to_be(true)
	expect(shown(app, '"Esc"')).to_be(true)
	expect(shown(app, '"Shift + Esc"')).to_be(true)
	app:click(`role:{ALL}`)
	settle(app)
	expect(app:state("stop_calls")).to_be("stop_everything:s1")
	expect(select(2, tostring(app:state("calls")):gsub("interrupt:s1", ""))).to_be(1)
	expect(shown(app, ALL)).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("Stop: the menu's first choice stops this chat only", function()
	local app = started({ "seven_side_chats" })
	app:click(ARROW)
	settle(app)
	app:click(`role:{THIS}`)
	settle(app)
	expect(app:state("calls")).to_contain("interrupt:s1")
	expect(app:state("stop_calls")).to_be("")
	expect(shown(app, THIS)).to_be(false)
end)

test("Stop: the menu counts one side chat, and says what a chat without any keeps", function()
	local app = started({ "one_side_chat" })
	app:click(ARROW)
	settle(app)
	expect(shown(app, "1 side chat keeps going")).to_be(true)
	expect(shown(app, "This chat and its side chat")).to_be(true)
	app:command("side_chats_rest")
	settle(app)
	expect(shown(app, "Messages you sent still go through")).to_be(true)
	expect(shown(app, "Messages you sent wait until you send them")).to_be(true)
end)

test("Stop: a device that can't stop everything isn't offered it", function()
	for _, able in { "able_here_only", "able_there_only" } do
		local app = started({ "seven_side_chats", "on_box", able })
		expect(app:has('role:button "Stop"')).to_be(true)
		expect(app:has(ARROW)).to_be(false)
		app:click("role:textbox")
		app:key("shift+Escape")
		settle(app)
		expect(app:state("stop_calls")).to_be("")
		expect(app:state("calls")).never.to_contain("interrupt:s1")
		app:click('role:button "Stop"')
		expect(app:state("calls")).to_contain("interrupt:s1")
		app:command("chat_stops")
		settle(app)
		expect(shown(app, "7 side chats still running")).to_be(true)
		expect(app:has('role:button "Stop all"')).to_be(false)
		app:command("everything_stops")
		settle(app)
		expect(shown(app, "7 side chats stopped")).to_be(true)
		expect(app:has('role:button "Resume all"')).to_be(false)
		expect(app:has('role:button "Send"')).to_be(true)
		app:command("able")
		settle(app)
		expect(app:has('role:button "Resume all"')).to_be(true)
	end
end)

test("Stop: the menu names no keys once Escape is set not to stop", function()
	local app = started({ "seven_side_chats" })
	app:set_state("settings_escape_stops", false)
	app:click(ARROW)
	settle(app)
	expect(shown(app, THIS)).to_be(true)
	expect(shown(app, '"Esc"')).to_be(false)
	expect(shown(app, '"Shift + Esc"')).to_be(false)
	app:set_state("settings_escape_stops", true)
end)
