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
	app:command("seven_side_chats")
	app:command("start_reply")
	for _, c in also or {} do
		app:command(c)
	end
	settle(app)
	app:click("role:textbox")
	settle(app)
	return app
end

local function stops(app: any): string
	local this = select(2, tostring(app:state("calls")):gsub("interrupt:s1", ""))
	local all = select(2, tostring(app:state("stop_calls")):gsub("stop_everything:s1", ""))
	return `{this} this, {all} all`
end

local KEYS = { { key = "Escape", then_ = "1 this, 0 all" }, { key = "shift+Escape", then_ = "0 this, 1 all" } }

test("Stop keys: Escape stops this chat, Shift+Escape everything", function()
	for _, k in KEYS do
		local app = started()
		app:key(k.key)
		settle(app)
		expect(stops(app)).to_be(k.then_)
	end
end)

test("Stop keys: they work with the keyboard nowhere, and with a draft in the composer", function()
	for _, k in KEYS do
		local app = started()
		app:type("role:textbox", "half a thought")
		app:key(k.key)
		settle(app)
		expect(stops(app)).to_be(k.then_)
		expect(app:text("role:textbox")).to_be("half a thought")
	end
end)

test("Stop keys: with Cmd, Alt or Ctrl held they stop nothing", function()
	local app = started()
	for _, key in { "cmd+Escape", "alt+Escape", "ctrl+Escape", "cmd+shift+Escape" } do
		app:key(key)
		settle(app)
	end
	expect(stops(app)).to_be("0 this, 0 all")
end)

test("Stop keys: an open menu takes either key first, and the next press stops", function()
	for _, k in KEYS do
		local app = started()
		app:click(ARROW)
		settle(app)
		expect(shown(app, 'menuitem "Stop everything"')).to_be(true)
		app:key(k.key)
		settle(app)
		expect(shown(app, 'menuitem "Stop everything"')).to_be(false)
		expect(stops(app)).to_be("0 this, 0 all")
		app:key(k.key)
		settle(app)
		expect(stops(app)).to_be(k.then_)
	end
end)

test("Stop keys: an open picker takes either key first", function()
	for _, k in KEYS do
		local app = started()
		app:click('role:button "Model"')
		settle(app)
		expect(shown(app, 'option "Opus"')).to_be(true)
		app:key(k.key)
		settle(app)
		expect(shown(app, 'option "Opus"')).to_be(false)
		expect(stops(app)).to_be("0 this, 0 all")
	end
end)

test("Stop keys: an open search closes first, wherever the keyboard is", function()
	for _, k in KEYS do
		for _, from in { "search", "composer" } do
			local app = started()
			app:command("find_open")
			settle(app)
			expect(app:has("#chat-find")).to_be(true)
			if from == "composer" then
				app:click('role:textbox "Message"')
				settle(app)
			end
			app:key(k.key)
			settle(app)
			expect(app:has("#chat-find")).to_be(false)
			expect(stops(app)).to_be("0 this, 0 all")
		end
	end
end)

test("Stop keys: a mention list closes first", function()
	for _, k in KEYS do
		local app = started()
		app:type("role:textbox", "@")
		settle(app)
		expect(shown(app, 'listbox "Results"')).to_be(true)
		app:key(k.key)
		settle(app)
		expect(shown(app, 'listbox "Results"')).to_be(false)
		expect(stops(app)).to_be("0 this, 0 all")
	end
end)

test("Stop keys: Escape answers a question's page before it stops the chat", function()
	local app = started({ "ask_question" })
	app:key("Escape")
	settle(app)
	expect(stops(app)).to_be("0 this, 0 all")
end)

test("Stop keys: a chat at rest is left alone, its running side chats stopped by Shift+Escape", function()
	local app = started()
	app:command("chat_stops")
	settle(app)
	app:key("Escape")
	settle(app)
	expect(stops(app)).to_be("0 this, 0 all")
	app:click("role:textbox")
	app:key("shift+Escape")
	settle(app)
	expect(stops(app)).to_be("0 this, 1 all")
	app:command("side_chats_rest")
	settle(app)
	app:key("shift+Escape")
	settle(app)
	expect(stops(app)).to_be("0 this, 1 all")
end)

test("Stop keys: set not to stop, neither key does", function()
	local app = started()
	app:set_state("settings_escape_stops", false)
	for _, k in KEYS do
		app:click("role:textbox")
		app:key(k.key)
		settle(app)
	end
	expect(stops(app)).to_be("0 this, 0 all")
	app:set_state("settings_escape_stops", true)
end)
