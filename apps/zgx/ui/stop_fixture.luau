local node = require("./chat_fixture")
local store = require("@app/screens/chat/store")
local sessions = require("@account/sessions")

local calls = ui.state("stop_calls", "")
local function note(what: string)
	calls:set(if calls:peek() == "" then what else `{calls:peek()},{what}`)
end

local FAILS = ui.state("fixture_stops_fail", false)
local function answered(): any
	return {
		after = function(_self: any, ok: (any) -> (), err: (any) -> ())
			if FAILS:peek() then
				err("failed")
			else
				ok(nil)
			end
		end,
	}
end
local stub = sessions :: any
stub.stop_everything = function(id: string): any
	note(`stop_everything:{id}`)
	return answered()
end
stub.resume_everything = function(id: string): any
	note(`resume_everything:{id}`)
	return answered()
end
local chats = store :: any
local plain_queue = chats.queue
chats.queue = function(id: string, op: any, failed: (() -> ())?)
	if op.op == "move" then
		note(`move:{op.item}:{op.to}`)
	end
	plain_queue(id, op, failed)
end
ui.command { id = "stops_fail", title = "Stop everything and Resume all fail", run = function()
	FAILS:set(true)
end }

local TITLES = {
	"Fix the footer links",
	"Write the release notes",
	"Check the sign-in page",
	"Update the price table",
	"Test the import",
	"Draft the changelog",
}
local function side(id: string, parent: string, title: string, status: string?, device: string?): any
	return { id = id, parent = parent, title = title, device = device or "mac", status = status, updated = 10, created = 10, child_kind = "side" }
end

local function change(patch: (now: any) -> ())
	local now = table.clone(sessions.now:peek() :: any)
	patch(now)
	sessions.now:set(now)
end
local function on_row(id: string, fields: { [string]: any })
	change(function(now: any)
		now.chats = table.clone(now.chats)
		for i, c in now.chats do
			if c.id == id then
				local row = table.clone(c)
				for k, v in fields do
					row[k] = if v == ui.null then nil else v
				end
				now.chats[i] = row
			end
		end
	end)
end
local function able(which: { [string]: boolean })
	change(function(now: any)
		now.devices = table.clone(now.devices)
		for i, d in now.devices do
			local device = table.clone(d)
			device.stops_everything = which[d.id] == true
			now.devices[i] = device
		end
	end)
end
local function side_chats(id: string, status: string?)
	change(function(now: any)
		local list = {}
		for i, title in TITLES do
			table.insert(list, side(`c{i}`, id, title, status))
		end
		table.insert(list, side("rested", id, "Look up the old address"))
		now.children = { [id] = list, c1 = { side("c7", "c1", "Read the footer tests", status, "box") } }
	end)
end
local function session(fields: { [string]: any })
	local s = table.clone(store.session:peek() :: any)
	for k, v in fields do
		s[k] = v
	end
	store.session:set(s)
end
local function here(): string
	return (store.session:peek() :: any).id
end
local STOPPED = { "c1", "c2", "c3", "c4", "c5", "c6", "c7" }

ui.command { id = "able", title = "Every device can stop everything", run = function()
	able({ mac = true, box = true })
end }
ui.command { id = "able_here_only", title = "Only this device can stop everything", run = function()
	able({ mac = true })
end }
ui.command { id = "able_there_only", title = "Only the other device can stop everything", run = function()
	able({ box = true })
end }
ui.command { id = "on_box", title = "The open chat runs on the build box", run = function()
	on_row(here(), { device = "box" })
end }
ui.command { id = "seven_side_chats", title = "Seven side chats run", run = function()
	side_chats(here(), "working")
end }
ui.command { id = "one_side_chat", title = "One side chat runs", run = function()
	local id = here()
	change(function(now: any)
		now.children = { [id] = { side("c1", id, "Fix the footer links", "working"), side("rested", id, "Look up the old address") } }
	end)
end }
ui.command { id = "side_chats_rest", title = "The side chats finish", run = function()
	side_chats(here(), nil)
end }

local function end_reply()
	local n = store.messages:len()
	local asked = if n > 0 then store.messages:peek()[n] else nil
	if asked and asked.role == "user" and asked.waiting then
		store.messages:remove(n)
		n -= 1
	end
	local m = if n > 0 then store.messages:peek()[n] else nil
	if m and m.streaming then
		ui.batch(function()
			store.messages:set_key({ n, "text" }, store.draft:peek().text)
			store.messages:set_key({ n, "streaming" }, false)
			store.draft:set { id = "", text = "" }
		end)
	end
end
ui.command { id = "queued", title = "A message waits its turn", run = function()
	session({ queue = { { id = "q1", text = "just leave it as contact@quickvids" } } })
end }
ui.command { id = "chat_stops", title = "The chat's turn stops", run = function()
	end_reply()
	session({ running = false })
	on_row(here(), { interrupted = true, status = ui.null })
end }
ui.command { id = "queued_goes", title = "The waiting message starts the chat again", run = function()
	store.messages:push { id = "q1", role = "user", text = "just leave it as contact@quickvids", waiting = "working", since = os.time() }
	session({ running = true, queue = {} })
	on_row(here(), { interrupted = false, status = "working" })
end }
ui.command { id = "next_turn_ends", title = "That turn finishes by itself", run = function()
	local n = store.messages:len()
	store.messages:set_key({ n, "waiting" }, ui.null)
	store.messages:push { id = "after", role = "assistant", text = "Left as it is.", model = "Opus" }
	session({ running = false })
	on_row(here(), { interrupted = false, status = ui.null, turn = "t2" })
end }
ui.command { id = "everything_stops", title = "The chat and its side chats stop, its message kept", run = function()
	end_reply()
	side_chats(here(), nil)
	session({ running = false, queue = { { id = "q1", text = "just leave it as contact@quickvids", held = true }, { id = "q2", text = "and check the footer too", held = true } } })
	on_row(here(), { interrupted = true, status = ui.null, stopped = { since = os.time(), own_turn = true, chats = STOPPED, stop_ids = { "s1" } } })
end }
ui.command { id = "one_unsent", title = "Only one message is kept", run = function()
	session({ queue = { { id = "q1", text = "just leave it as contact@quickvids", held = true } } })
end }
ui.command { id = "mixed_queue", title = "A kept message between two that wait their turn", run = function()
	session({ running = true, queue = { { id = "w1", text = "First in line" }, { id = "q1", text = "Kept back", held = true }, { id = "w2", text = "Second in line" } } })
end }
ui.command { id = "only_this_stops", title = "The chat stops with Stop everything and has no side chats", run = function()
	end_reply()
	session({ running = false })
	on_row(here(), { interrupted = true, status = ui.null, stopped = { since = os.time(), own_turn = true, chats = {}, stop_ids = { "s1" } } })
end }
ui.command { id = "everything_resumes", title = "The chat and its side chats go on", run = function()
	side_chats(here(), "working")
	session({ running = true })
	on_row(here(), { interrupted = false, status = "working", stopped = ui.null })
end }

return ui.div { w_full = true, h_full = true, bg = "$zeron.window", node }
