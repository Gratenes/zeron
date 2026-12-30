local ds = require("@ds")
local sessions = require("@account/sessions")

local M = {}

export type Strip = { kind: "running" | "stopped", count: number }
type Press = { at: number, turn: string?, tail: string?, side_chats: { string } }

local RESTART = 30
local SETTLE_MS = 1500

local presses = ui.state("chat_stop_presses", {} :: { [string]: Press | false })
local ending = ui.state("chat_stop_ending", {} :: { [string]: number | false })
local ended = 0

function M.pressed(id: string, messages: any?)
	local row = sessions.row(id)
	local n = if messages then messages:len() else 0
	local last = if n > 0 then messages:at(n) else nil
	presses:set_key({ id }, {
		at = os.time(),
		turn = if row then row.turn else nil,
		tail = if last then last.id else nil,
		side_chats = sessions.running_below(id),
	})
end

function M.restarts_until(id: string, message: string?): number?
	local p = presses:get()[id]
	if not p or message == p.tail or os.time() - p.at >= RESTART then
		return nil
	end
	return p.at + RESTART
end

function M.side_chats(id: string?): number
	return if id then #sessions.running_below(id) else 0
end

function M.strip(id: string?): Strip?
	local row = if id then sessions.row(id) else nil
	if not id or not row then
		return nil
	end
	local stopped = row.stopped
	if stopped and (stopped.own_turn or #stopped.chats > 0) then
		return { kind = "stopped", count = #stopped.chats }
	end
	local running = sessions.running_below(id)
	if #running == 0 or ending:get()[id] then
		return nil
	end
	local p = presses:get()[id]
	local left_running = row.interrupted == true
	if p and p.turn == row.turn then
		for _, c in running do
			left_running = left_running or table.find(p.side_chats, c) ~= nil
		end
	end
	return if left_running then { kind = "running", count = #running } else nil
end

function M.closing(id: string?): string?
	local row = if id then sessions.row(id) else nil
	local stopped = row and row.stopped
	if not stopped or not stopped.own_turn then
		return nil
	end
	local n = #stopped.chats
	return if n > 0 then ui.t("chat.stops.stopped", { n = n }):get() else ui.t("chat.stops.stopped_alone"):get()
end

function M.everything(id: string)
	presses:set_key({ id }, false)
	ended += 1
	local mine = ended
	ending:set_key({ id }, mine)
	local function settled()
		if ending:peek()[id] == mine then
			ending:set_key({ id }, false)
		end
	end
	sessions.stop_everything(id):after(function()
		ui.after(SETTLE_MS, settled)
	end, function()
		settled()
		ds.toast.show { title = ui.t("chat.stops.stop_failed"):get(), tone = "danger" }
	end)
end

function M.resume(id: string)
	sessions.resume_everything(id):after(function() end, function()
		ds.toast.show { title = ui.t("chat.stops.resume_failed"):get(), tone = "danger" }
	end)
end

function M.bind(b: { id: () -> string?, unsent: State<{ any }>, keys: () -> boolean }): any
	return {
		everything = function(): boolean
			local id = b.id()
			return id ~= nil and sessions.stops_everything(id)
		end,
		keys = b.keys,
		side_chats = function(): number
			return M.side_chats(b.id())
		end,
		strip = function(): Strip?
			return M.strip(b.id())
		end,
		unsent = b.unsent,
		on_everything = function()
			local id = b.id()
			if id then
				M.everything(id)
			end
		end,
		on_resume = function()
			local id = b.id()
			if id then
				M.resume(id)
			end
		end,
	}
end

return M
