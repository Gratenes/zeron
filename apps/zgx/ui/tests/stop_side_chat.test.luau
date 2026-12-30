local TAB = ".side-chat-tab"
local BOX = `{TAB} >> role:textbox`

local function settle(app: any)
	app:frames(30)
end

local function started(): any
	local app = mount("stop_lane_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	settle(app)
	app:command("parent_runs")
	app:command("side_runs")
	settle(app)
	return app
end

test("Stop in a side chat: its button stops it alone, its menu everything below it", function()
	local app = started()
	app:click(`{TAB} >> role:button "Stop"`)
	settle(app)
	expect(app:state("calls")).to_contain("stop:side-a")
	expect(app:state("stop_calls")).to_be("")
	app:click(`{TAB} >> role:button "More ways to stop"`)
	settle(app)
	expect(app:tree()).to_contain("2 side chats keep going")
	expect(app:tree()).to_contain("This chat and its 2 side chats")
	app:click('role:menuitem "Stop everything"')
	settle(app)
	expect(app:state("stop_calls")).to_be("stop_everything:side-a")
	expect(app:error()).to_be(nil)
end)

test("Stop in a side chat: Escape stops it, Shift+Escape it and its own, never the chat around it", function()
	for key, want in { ["Escape"] = { "stop:side-a", "" }, ["shift+Escape"] = { "", "stop_everything:side-a" } } do
		local app = started()
		app:click(BOX)
		app:key(key)
		settle(app)
		local calls = tostring(app:state("calls"))
		if want[1] ~= "" then
			expect(calls).to_contain(want[1])
		else
			expect(calls).never.to_contain("stop:side-a")
		end
		expect(calls).never.to_contain("stop:chat-1")
		expect(app:state("stop_calls")).to_be(want[2])
	end
end)

test("Stop in a side chat: its strip counts its own side chats, and offers Resume all after Stop everything", function()
	local app = started()
	app:click(`{TAB} >> role:button "Stop"`)
	app:command("side_stops")
	settle(app)
	expect(app:tree(`{TAB} >> #composer-stopped`)).to_contain("2 side chats still running")
	app:click(`{TAB} >> #composer-stopped >> role:button "Stop all"`)
	app:command("side_all_stop")
	settle(app)
	expect(app:state("stop_calls")).to_be("stop_everything:side-a")
	local strip = app:tree(`{TAB} >> #composer-stopped`)
	expect(strip).to_contain("2 side chats stopped")
	expect(strip).to_contain("Then the docs")
	expect(app:tree(TAB)).to_contain("Stopped this chat and 2 side chats.")
	app:click(`{TAB} >> #composer-stopped >> role:button "Send"`)
	settle(app)
	expect(app:state("calls")).to_contain("queue:side-a:send:q9")
	app:click(`{TAB} >> #composer-stopped >> role:button "Resume all"`)
	settle(app)
	expect(app:state("stop_calls")).to_be("stop_everything:side-a,resume_everything:side-a")
	expect(app:error()).to_be(nil)
end)
