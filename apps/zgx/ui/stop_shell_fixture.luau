local store = require("@app/screens/chat/store") :: any
local kept = {}
for _, name in { "escape", "escape_chat", "stop", "closes_find" } do
	kept[name] = store[name]
end
local node = require("./shell_fixture")
local sessions = require("@account/sessions")
for name, f in kept do
	store[name] = f
end

local calls = ui.state("stop_calls", "")
local function note(what: string)
	calls:set(if calls:peek() == "" then what else `{calls:peek()},{what}`)
end
store.interrupt = function(id: string)
	note(`this:{id}`)
end
local stub = sessions :: any
stub.stop_everything = function(id: string): any
	note(`all:{id}`)
	return { after = function(_self: any, ok: (any) -> ())
		ok(nil)
	end }
end

ui.command { id = "stop.running", title = "The open chat runs, with a side chat", run = function()
	local now = table.clone(sessions.now:peek() :: any)
	now.devices = table.clone(now.devices)
	for i, d in now.devices do
		local device = table.clone(d)
		device.stops_everything = true
		now.devices[i] = device
	end
	now.children = { a1 = { { id = "a1-side", parent = "a1", title = "Read the log", device = "mac", status = "working", updated = 1, created = 1, child_kind = "side" } } }
	sessions.now:set(now)
	store.session:set({ id = "a1", state = "ready", title = "Fix the build", harness = "claude-code", model = "opus", project = "atlas", device = "mac", cwd = "/work/atlas", running = true })
end }

return node
