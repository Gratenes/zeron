local node = require("./lanes_fixture")
local lanes = require("@app/screens/chat/lanes")
local store = require("@app/screens/chat/store")
local sessions = require("@account/sessions")

local calls = ui.state("stop_calls", "")
local function answered(what: string): any
	calls:set(if calls:peek() == "" then what else `{calls:peek()},{what}`)
	return { after = function(_self: any, ok: (any) -> ())
		ok(nil)
	end }
end
local stub = sessions :: any
stub.stop_everything = function(id: string): any
	return answered(`stop_everything:{id}`)
end
stub.resume_everything = function(id: string): any
	return answered(`resume_everything:{id}`)
end

local function change(side: { [string]: any }, below: { any }?, able: boolean?)
	local now = table.clone(sessions.now:peek() :: any)
	local children = table.clone(now.children)
	local rows = table.clone(children["chat-1"])
	for i, c in rows do
		if c.id == "side-a" then
			local row = table.clone(c)
			for k, v in side do
				row[k] = if v == ui.null then nil else v
			end
			rows[i] = row
		end
	end
	children["chat-1"] = rows
	if below then
		children["side-a"] = below
	end
	now.children = children
	if able then
		now.devices = table.clone(now.devices)
		for i, d in now.devices do
			local device = table.clone(d)
			device.stops_everything = true
			now.devices[i] = device
		end
	end
	sessions.now:set(now)
end
local function side_says(fields: { [string]: any })
	local session = lanes.view("tab1").session
	local now = table.clone(session:peek() or {})
	for k, v in fields do
		now[k] = v
	end
	session:set(now)
end
local function below(status: string?): { any }
	local out = {}
	for i, title in { "Read the test log", "Run the slow tests" } do
		table.insert(out, { id = `deep-{i}`, parent = "side-a", title = title, device = "d", status = status, updated = 1, created = 1, child_kind = "side" })
	end
	return out
end

ui.command { id = "side_runs", title = "The side chat runs, with two of its own", run = function()
	side_says({ running = true })
	change({ status = "working" }, below("working"), true)
end }
ui.command { id = "side_stops", title = "Only the side chat stops", run = function()
	side_says({ running = false })
	change({ status = ui.null, interrupted = true })
end }
ui.command { id = "side_all_stop", title = "The side chat and its own stop, a message kept", run = function()
	side_says({ running = false, queue = { { id = "q9", text = "Then the docs", held = true } } })
	change({ status = ui.null, interrupted = true, stopped = { since = os.time(), own_turn = true, chats = { "deep-1", "deep-2" }, stop_ids = { "s1" } } }, below(nil))
end }
ui.command { id = "parent_runs", title = "The chat around it runs too", run = function()
	local s = table.clone(store.session:peek() :: any)
	s.running = true
	store.session:set(s)
end }

return node
