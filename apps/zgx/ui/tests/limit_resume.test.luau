-- The composer of a chat whose turn a usage limit stopped, waiting to
-- resume by itself at the reset (the engine's `GetLimitResume`): it asks
-- after the chat, says when it resumes, and its "Don't resume" takes it back
-- (`CancelLimitResume`). A chat with nothing waiting says nothing of it.

local function mounted(resumes: { [string]: any }?): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 700)
	app:frames(30)
	if resumes then
		app:set_state("agents.limit_resumes", resumes)
	end
	app:frames(10)
	return app
end

-- 3:40 PM today, local time (what the line says is the device's clock).
local function at_340(): number
	local d = os.date("*t") :: any
	d.hour, d.min, d.sec = 15, 40, 0
	return os.time(d) * 1000
end

test("the open chat is asked after: does its stopped turn resume by itself", function()
	local app = mounted()
	expect(app:state("calls")).to_contain("watch_resume::s1")
end)

test("a chat waiting for its limit to reset says when it resumes, and can be told not to", function()
	local app = mounted({ [""] = { s1 = at_340() } })
	expect(app:has('~"resumes by itself at 3:40 PM"')).to_be(true)
	-- (Its action is in the composer's alerts, as every notice's is.)
	app:click('role:button "Open Alerts"')
	app:wait("#never-shown", { timeout_ms = 320 })
	app:click('role:button "Don\'t resume"')
	app:frames(10)
	expect(app:state("calls")).to_contain("cancel_resume::s1")
end)

test("a chat with nothing waiting says nothing of a reset", function()
	local app = mounted({ [""] = { other = at_340() } })
	expect(app:has('~"resumes by itself"')).to_be(false)
	expect(app:has('role:button "Don\'t resume"')).to_be(false)
end)
