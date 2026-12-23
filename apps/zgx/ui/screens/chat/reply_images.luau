-- The pictures a reply names (`![alt](path)`), as Zeron's transcript draws them (crates/ui/src/reply_images.rs): only a path on the chat's own device, absolute or

local paths = require("@app/screens/chat/picture_paths")

local M = {}

export type Picture = {
	state: "loading" | "ready" | "failed",
	src: string?,
	error: string?,
	path: string?,
	here: boolean?,
	tries: number?,
	retry: number?,
}
export type Pictures = {
	resolve: (src: string) -> Picture?,
	fetch: (src: string) -> (),
	-- Fork (inline video): a video shown in the chat: played here (ds/video_player.luau),
	-- done with, or opened in the system player.
	play: ((path: string, bytes: number?) -> any)?,
	stop: ((token: string) -> ())?,
	open_system: ((path: string, bytes: number?) -> any)?,
}
type Session = { id: string, device: string?, cwd: string? }

local PICTURES = ui.state("reply_images", {} :: { [string]: Picture })
local LOADS = 4
local BACKOFF = { 3000, 10000, 30000, 90000 }
local running = 0
local waiting: { () -> () } = {}

M.read = function(target: { chat: string, device: string? }, path: string): any
	return ui.call("files.chat_image", { target = target, path = path })
end

-- The path of a picture a reply names, in a chat whose folder is `cwd`, or
-- nil when it isn't one to draw (screens/chat/picture_paths).
M.path = paths.picture

local function key_of(s: Session, path: string): string
	return `{s.device or "here"}|{s.id}|{path}`
end

local function put(key: string, picture: Picture)
	local now = table.clone(PICTURES:peek())
	now[key] = picture
	PICTURES:set(now)
end

local function next_read()
	while running < LOADS and #waiting > 0 do
		local go = table.remove(waiting, 1) :: () -> ()
		go()
	end
end

export type Read = (target: { chat: string, device: string? }, path: string) -> any

local function provider(session: () -> Session?, read: Read, path_of: (src: string, s: Session) -> string?, here_ok: boolean): Pictures
	local function find(src: string): (Session?, string?)
		local s = session()
		if not s or not s.id then
			return nil, nil
		end
		return s, path_of(src, s)
	end
	local function local_to(s: Session): boolean
		local here = (s :: any).here
		return here_ok and (s.device == nil or s.device == "" or s.device == here)
	end
	local function on_this_mac(s: Session): boolean
		local here = (s :: any).here
		return s.device == nil or s.device == "" or s.device == here
	end
	return {
		resolve = function(src: string): Picture?
			local s, path = find(src)
			if not s or not path then
				return nil
			end
			local here = on_this_mac(s)
			if local_to(s) then
				return { state = "ready", src = path, path = path, here = true }
			end
			local p = PICTURES:get()[key_of(s, path)]
			if not p then
				return { state = "loading", path = path, here = here }
			end
			local out = table.clone(p) :: any
			out.path, out.here = path, here
			return out
		end,
		fetch = function(src: string)
			local s, path = find(src)
			if not s or not path or local_to(s) then
				return
			end
			local key = key_of(s, path)
			local was = PICTURES:peek()[key]
			if was and not (was.state == "failed" and was.retry and ui.now() >= was.retry) then
				return
			end
			local tries = if was then was.tries or 0 else 0
			if not was then
				put(key, { state = "loading" })
			else
				local still = table.clone(was) :: any
				still.retry = nil
				put(key, still)
			end
			local target = { chat = s.id, device = s.device }
			table.insert(waiting, function()
				running += 1
				local function done(picture: Picture)
					running -= 1
					if picture.state == "failed" then
						tries += 1
						picture.tries = tries
						local wait = BACKOFF[tries]
						picture.retry = if wait then ui.now() + wait else nil
					end
					put(key, picture)
					next_read()
				end
				local ok, promise = pcall(read, target, path :: string)
				if not ok or not promise then
					done({ state = "failed", error = if ok then ui.t("chat.reply_images.couldnt_read"):get() else tostring(promise) })
					return
				end
				promise:after(function(got: any)
					if type(got) == "table" and type(got.src) == "string" then
						done({ state = "ready", src = got.src })
					else
						done({ state = "failed", error = ui.t("chat.reply_images.couldnt_read"):get() })
					end
				end, function(err: any)
					done({ state = "failed", error = tostring(err) })
				end)
			end)
			next_read()
		end,
	}
end

function M.for_session(session: () -> Session?, read: Read?): Pictures
	return provider(session, read or M.read, function(src: string, s: Session): string?
		return M.path(src, s.cwd)
	end, false)
end

M.read_attachment = function(target: { chat: string, device: string? }, path: string): any
	return ui.call("files.attachment", { target = target, path = path })
end

function M.for_attachments(session: () -> Session?, read: Read?): Pictures
	local pictures = provider(session, read or M.read_attachment, function(src: string, _s: Session): string?
		return if src ~= "" then src else nil
	end, true)
	local function ask(what: string): (path: string, bytes: number?) -> any
		return function(path: string, bytes: number?): any
			local s = session()
			if not s or not s.id then
				return nil
			end
			return ui.call(what, { target = { chat = s.id, device = s.device }, path = path, bytes = bytes })
		end
	end
	pictures.play = ask("files.play_video")
	pictures.open_system = ask("files.open_video")
	pictures.stop = function(token: string)
		ui.invoke("files.close_video", token)
	end
	return pictures
end

function M.forget()
	PICTURES:set({})
	running = 0
	waiting = {}
end

return M
