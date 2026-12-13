-- Chats in windows of their own (screens/shell/windows): a tab moved out of the
-- main window, a sidebar row opened in one, and back.

local function open(app: any, title: string)
	app:click(`#shell-sidebar >> role:button "{title}"`)
	app:frames(30)
end

local function route_has(app: any, id: string): boolean
	return tostring(app:state("shell_route_path")):find(id, 1, true) ~= nil
end

local function tab_keys(app: any): string
	local out: { string } = {}
	for _, t in app:state("inset_split_trees") :: any do
		table.insert(out, t.key or t.id)
	end
	return table.concat(out, ",")
end

local function windows_of(app: any): { any }
	return (app:state("shell_windows") or {}) :: any
end

-- Each window's tabs, "a2|b1,b2" (the chosen one starred: "a2*").
local function shape(app: any): string
	local out: { string } = {}
	for _, w in windows_of(app) do
		local tabs: { string } = {}
		for _, t in w.tabs do
			table.insert(tabs, if t == w.active then `{t}*` else t)
		end
		table.insert(out, table.concat(tabs, ","))
	end
	return table.concat(out, "|")
end

-- Two kept tabs on the main window's top bar: "Fix the build" (a1), "Write the
-- docs" (a2), a2 showing.
local function two_tabs(): any
	local app = mount("shell_fixture.luau")
	app:resize(1400, 800)
	app:frames(30)
	open(app, "Fix the build")
	app:right_click('#shell-sidebar >> role:button "Write the docs"')
	app:frames(20)
	app:click('role:menuitem "Open in New Tab"')
	app:frames(30)
	expect(tab_keys(app)).to_be("a1,a2")
	expect(route_has(app, "a2")).to_be(true)
	return app
end

local function move_out(app: any, key: string)
	app:right_click(`#session-tab-{key}`)
	app:frames(20)
	app:click('role:menuitem "Move to New Window"')
	app:frames(30)
end

local function window_of(app: any, n: number?): any
	local w = windows_of(app)[n or 1]
	expect(w).never.to_be_nil()
	local win = app:window(w.id)
	expect(win).never.to_be_nil()
	win:frames(30)
	return win
end

test("a tab's Move to New Window: its chat in a window of its own, the main window showing the tab beside it", function()
	local app = two_tabs()
	move_out(app, "a2")
	expect(tab_keys(app)).to_be("a1")
	expect(route_has(app, "a1")).to_be(true)
	expect(shape(app)).to_be("a2*")
	local win = window_of(app)
	expect(win:has('#window-tabs-' .. windows_of(app)[1].id .. ' >> role:tab "Write the docs"')).to_be(true)
	expect(win:wait('#window-chat-a2 >> "This is a2"', { timeout_ms = 5000 })).to_be(true)
	expect(win:has('#window-chat-a2 >> role:textbox "Message"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("the sidebar's Open in New Window: the chat in a window of its own, the main window as it was", function()
	local app = two_tabs()
	app:right_click('#shell-sidebar >> role:button "Tidy the tests"')
	app:frames(20)
	app:click('role:menuitem "Open in New Window"')
	app:frames(30)
	expect(tab_keys(app)).to_be("a1,a2")
	expect(route_has(app, "a2")).to_be(true)
	expect(shape(app)).to_be("a3*")
	local win = window_of(app)
	expect(win:wait('#window-chat-a3 >> "This is a3"', { timeout_ms = 5000 })).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a chat in a window of its own, opened from the sidebar, stays there: the main window as it was", function()
	local app = two_tabs()
	move_out(app, "a2")
	open(app, "Write the docs")
	expect(route_has(app, "a1")).to_be(true)
	expect(tab_keys(app)).to_be("a1")
	expect(shape(app)).to_be("a2*")
	expect(app:error()).to_be_nil()
end)

test("Open in New Tab takes a chat back from its window, which closes with its last tab", function()
	local app = two_tabs()
	move_out(app, "a2")
	app:right_click('#shell-sidebar >> role:button "Write the docs"')
	app:frames(20)
	app:click('role:menuitem "Open in New Tab"')
	app:frames(30)
	expect(tab_keys(app)).to_be("a1,a2")
	expect(route_has(app, "a2")).to_be(true)
	expect(shape(app)).to_be("")
	expect(app:error()).to_be_nil()
end)

test("a window's tab's Move to Main Window: back on the main window's top bar, shown", function()
	local app = two_tabs()
	move_out(app, "a2")
	local win = window_of(app)
	win:right_click('role:tab "Write the docs"')
	win:frames(20)
	win:click('role:menuitem "Move to Main Window"')
	app:frames(30)
	expect(shape(app)).to_be("")
	expect(tab_keys(app)).to_be("a1,a2")
	expect(route_has(app, "a2")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a window's tabs: a click chooses one, its × closes it, and ⌘⇧T brings it back in the main window", function()
	local app = two_tabs()
	move_out(app, "a2")
	app:right_click('#shell-sidebar >> role:button "Tidy the tests"')
	app:frames(20)
	app:click('role:menuitem "Open in New Window"')
	app:frames(30)
	expect(shape(app)).to_be("a2*|a3*")
	-- (Both in one window: the second's tab moved into the first's, as a drag back does.)
	app:set_state("shell_windows", { { id = windows_of(app)[1].id, tabs = { "a2", "a3" }, active = "a3" } })
	app:frames(30)
	local win = window_of(app)
	expect(win:wait('#window-chat-a3 >> "This is a3"', { timeout_ms = 5000 })).to_be(true)
	win:click('role:tab "Write the docs"')
	win:frames(30)
	expect(shape(app)).to_be("a2*,a3")
	expect(win:wait('#window-chat-a2 >> "This is a2"', { timeout_ms = 5000 })).to_be(true)
	win:click('#window-tab-a2 >> role:button "Close tab"')
	app:frames(30)
	expect(shape(app)).to_be("a3*")
	app:command("shell.reopen_tab")
	app:frames(30)
	expect(tab_keys(app)).to_be("a1,a2")
	expect(route_has(app, "a2")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a window closed by the person: its tabs closed, ⌘⇧T brings them back in the main window", function()
	local app = two_tabs()
	move_out(app, "a2")
	local win = window_of(app)
	win:close()
	app:frames(30)
	expect(shape(app)).to_be("")
	expect(app:window(`windows0:x`)).to_be_nil()
	app:command("shell.reopen_tab")
	app:frames(30)
	expect(tab_keys(app)).to_be("a1,a2")
	expect(app:error()).to_be_nil()
end)

test("a chat deleted leaves its window's tab, and the window with its last", function()
	local app = two_tabs()
	move_out(app, "a2")
	expect(shape(app)).to_be("a2*")
	app:set_state("shell_windows", { { id = windows_of(app)[1].id, tabs = { "a2", "gone" }, active = "gone" } })
	app:frames(30)
	expect(shape(app)).to_be("a2*")
	expect(app:error()).to_be_nil()
end)

test("a window's tab dragged along its strip goes before the tab it's dropped on, chosen", function()
	local app = two_tabs()
	move_out(app, "a2")
	local key = windows_of(app)[1].id
	app:set_state("shell_windows", { { id = key, tabs = { "a2", "a3", "b1" }, active = "a2" } })
	app:frames(30)
	local win = window_of(app)
	win:drag("#window-tab-b1", "#window-tab-a2")
	app:frames(30)
	expect(shape(app)).to_be("b1*,a2,a3")
	expect(win:wait('#window-chat-b1 >> "This is b1"', { timeout_ms = 5000 })).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a window's title is its chosen tab's chat's", function()
	local app = two_tabs()
	move_out(app, "a2")
	local key = windows_of(app)[1].id
	expect(app:state(`window.{key}.title`)).to_be("Write the docs")
	app:set_state("shell_windows", { { id = key, tabs = { "a2", "a3" }, active = "a3" } })
	app:frames(10)
	expect(app:state(`window.{key}.title`)).to_be("Tidy the tests")
	expect(app:error()).to_be_nil()
end)
