-- A turn a usage limit stopped, resuming by itself when the limit resets
-- (the engine's `GetLimitResume`): the composer's line saying when, and its
-- "Don't resume".

local agents = require("@account/agents")
local sessions = require("@account/sessions")
local locale = require("@ds/locale")

local M = {}

-- The device key the agents state uses: "" for this device; none for a
-- Cloud machine (its turns are its own).
local function key_of(s: any): string?
	if s == nil or s.id == nil then
		return nil
	end
	local device = s.device
	if device == nil or device == sessions.here:peek() then
		return ""
	end
	return device
end

-- Asks again whether `s`'s chat waits for a reset (each time it changes).
function M.watch(s: any)
	local key = key_of(s)
	if key then
		agents.watch_resume(key, s.id)
	end
end

-- When `s`'s stopped turn resumes (epoch ms), if it waits.
function M.at(s: any): number?
	local key = key_of(s)
	if key == nil then
		return nil
	end
	return (agents.limit_resumes:get()[key] or {})[s.id]
end

-- The composer's line for `s`, if its turn waits for a reset.
function M.notice(s: any): any?
	local at = M.at(s)
	if at == nil then
		return nil
	end
	return {
		tone = "warning",
		text = locale.s("ds.limit_resume.line", { at = locale.clock(at / 1000) }),
		action = locale.s("ds.limit_resume.cancel"),
		limit_resume = true,
	}
end

-- The line's action: the turn won't resume. Whether `notice` was this line.
function M.cancel_if(notice: any?, s: any): boolean
	if notice == nil or notice.limit_resume ~= true then
		return false
	end
	local key = key_of(s)
	if key then
		agents.cancel_resume(key, s.id)
	end
	return true
end

return M
