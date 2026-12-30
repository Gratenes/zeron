local function settle(app: any)
	app:frames(40)
end

local KEYS = { ["Escape"] = "this:a1", ["shift+Escape"] = "all:a1" }

local function started(): any
	local app = mount("stop_shell_fixture.luau")
	app:resize(1200, 800)
	settle(app)
	app:click('#shell-sidebar >> role:button "Fix the build"')
	settle(app)
	app:command("stop.running")
	settle(app)
	expect(app:has('role:button "More ways to stop"')).to_be(true)
	return app
end

test("Stop in the window: with the keyboard on the sidebar, either key stops the open chat", function()
	for key, want in KEYS do
		local app = started()
		app:click('#shell-sidebar >> role:button "Fix the build"')
		settle(app)
		app:key(key)
		settle(app)
		expect(app:state("stop_calls")).to_be(want)
	end
end)

test("Stop in the window: an open dialog takes either key first", function()
	for key, want in KEYS do
		local app = started()
		app:command("shell.palette")
		settle(app)
		expect(app:state("shell_palette_open")).to_be(true)
		app:key(key)
		settle(app)
		expect(app:state("shell_palette_open")).to_be(false)
		expect(app:state("stop_calls")).to_be("")
		app:click("role:textbox \"Message\"")
		app:key(key)
		settle(app)
		expect(app:state("stop_calls")).to_be(want)
	end
end)

test("Stop in the window: a row's menu takes either key first", function()
	for key in KEYS do
		local app = started()
		app:right_click('#shell-sidebar >> role:button "Fix the build"')
		settle(app)
		local function open(): boolean
			for line in app:tree():gmatch("[^\n]+") do
				if line:find("menuitem ", 1, true) and not line:find(" hidden", 1, true) then
					return true
				end
			end
			return false
		end
		expect(open()).to_be(true)
		app:key(key)
		settle(app)
		expect(open()).to_be(false)
		expect(app:state("stop_calls")).to_be("")
	end
end)

test("Stop in the window: Settings and the panel keep either key to themselves", function()
	for key in KEYS do
		local app = started()
		app:command("shell.settings")
		app:frames(60)
		expect(app:has("#shell-settings")).to_be(true)
		app:key(key)
		settle(app)
		expect(app:state("stop_calls")).to_be("")
	end
	for key in KEYS do
		local app = started()
		app:click('#titlebar >> role:button "Panel"')
		app:frames(60)
		app:command("fixture.show_files")
		app:frames(60)
		app:click('#files-pane >> role:treeitem "README.md"')
		expect(app:wait('#file-viewer-head >> "README.md"', { timeout_ms = 15000 })).to_be(true)
		app:key(key)
		settle(app)
		expect(app:state("stop_calls")).to_be("")
	end
end)
