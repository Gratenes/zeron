-- Fork (inline video): the in-app video player, as the viewer (lightbox) shows it. The
-- controls and the playing are a page's (src/video_player.html), in a web view of its own
-- laid over the poster; this opens the video, makes the page, tells it what to play and does
-- what it asks for: another item, full screen, the system player, closing.
--
-- There is one page at most, so one video plays at a time. It goes, and the video's bytes
-- stop coming, as soon as nothing asks for a video: the viewer closed, another item shown,
-- the chat left.

local Button = require("@self/button")
local Icon = require("@self/icon")
local glass = require("@self/glass")
local locale = require("@self/locale")
local status = require("@self/status")
local toast = require("@self/toast")

local M = {}

export type Opened = { page: string, token: string, src: string, status: string }
export type Video = {
	path: string,
	bytes: number?,
	duration_ms: number?,
	-- Starts it for the player: a promise of `Opened`.
	play: () -> any,
	-- The player is done with it.
	stop: (token: string) -> (),
	-- Opens it in the system player, once it is whole: a promise.
	open_system: () -> any,
}
export type Shown = { video: Video, name: string, w: number?, h: number?, prev: boolean, next: boolean }
export type Rect = { x: number, y: number, w: number, h: number }
export type Options = {
	-- What is to play (tracked), nil for nothing.
	shown: () -> Shown?,
	-- Whether its page may show (tracked): not while the poster is on its way in or out.
	up: () -> boolean,
	-- Where, when it doesn't fill the window (tracked).
	box: () -> Rect,
	window: () -> { width: number, height: number },
	go: (by: number) -> (),
	close: () -> (),
	-- The video's own size, once the page has read it.
	sized: (path: string, w: number, h: number) -> (),
	-- The page has gone, the keys with it.
	left: () -> (),
}
export type Player = {
	-- It fills the window.
	full: () -> boolean,
	-- The controls show (they go while it plays and nobody moves).
	awake: () -> boolean,
	-- A key the page didn't get, the app having the focus. Whether it was the player's.
	key: (e: KeyEvent) -> boolean,
	leave_full: () -> (),
	open_system: () -> (),
	-- The page and what is said without one, over the poster.
	view: () -> Node,
}

-- (Tests stand in for these.)
function M.web(id: string, options: any): any
	return (ui :: any).web(id, options)
end
function M.page(props: any): Node
	return (ui :: any).webview(props)
end
function M.full_screen(on: boolean)
	ui.invoke("window.full_screen", on)
end
-- How long a page may take to say it is there.
M.PATIENCE = 15000

-- How loud and how fast, from one video to the next.
local SOUND = ui.state("sound", { volume = 1, muted = false, rate = 1 })

local KEYS: { [string]: boolean } = {
	[" "] = true,
	ArrowLeft = true,
	ArrowRight = true,
	ArrowUp = true,
	ArrowDown = true,
	Home = true,
	End = true,
	k = true,
	j = true,
	l = true,
	m = true,
	f = true,
	["<"] = true,
	[">"] = true,
}

local serial = 0

local function words(): { [string]: string }
	return {
		play = locale.s("ds.video_player.play"),
		pause = locale.s("ds.video_player.pause"),
		replay = locale.s("ds.video_player.replay"),
		mute = locale.s("ds.video_player.mute"),
		unmute = locale.s("ds.video_player.unmute"),
		muted = locale.s("ds.video_player.muted"),
		volume = locale.s("ds.video_player.volume"),
		volume_is = locale.s("ds.video_player.volume_is", { n = "{n}" }),
		speed = locale.s("ds.video_player.speed"),
		normal = locale.s("ds.video_player.normal"),
		more = locale.s("ds.video_player.more"),
		loop = locale.s("ds.video_player.loop"),
		open_system = locale.s("ds.video_player.open_system"),
		full_screen = locale.s("ds.video_player.full_screen"),
		exit_full_screen = locale.s("ds.video_player.exit_full_screen"),
		seek = locale.s("ds.video_player.seek"),
		seconds = locale.s("ds.video_player.seconds", { n = "{n}" }),
		previous = locale.s("ds.lightbox.previous_item"),
		next = locale.s("ds.lightbox.next_item"),
		loading = locale.s("ds.video_player.loading", { have = "{have}", size = "{size}" }),
		loading_plain = locale.s("ds.video_player.loading_plain"),
		getting_whole = locale.s("ds.video_player.getting_whole", { have = "{have}", size = "{size}" }),
		failed = locale.s("ds.video_player.failed"),
		failed_why = locale.s("ds.video_player.failed_why"),
		unsupported = locale.s("ds.video_player.unsupported"),
		unsupported_why = locale.s("ds.video_player.unsupported_why"),
		retry = locale.s("ds.video_player.retry"),
	}
end

local function theme(): { [string]: any }
	local function colour(name: string): string?
		local v = ui.theme.get(name)
		return if type(v) == "string" and string.sub(v, 1, 1) == "#" then v else nil
	end
	local kind = ui.theme.kind()
	local font = ui.theme.get("font.sans")
	return {
		dark = kind == "dark" or kind == "high-contrast",
		panel = colour("zeron.menu.solid"),
		ink = colour("text.primary"),
		accent = colour("accent"),
		edge = colour("border.subtle"),
		font = if type(font) == "string" then font else nil,
	}
end

-- A window's state by name, where the host has it (a test's may not).
local function window_is(name: string): boolean?
	local ok, v = pcall(function(): any
		return (ui :: any).window[name]:get()
	end)
	return if ok and type(v) == "boolean" then v else nil
end

local function plain(err: any): string?
	local said = if type(err) == "table" then err.message or err.error else err
	if said == nil then
		return nil
	end
	local line = string.match(tostring(said), "^%s*([^\n]*)") or ""
	-- (A call's failure begins with the call's name.)
	line = string.gsub(line, "^%u%a+:%s*", "")
	return if line == "" then nil else line
end

function M.use(o: Options): Player
	local phase = ui.use_state("idle" :: "idle" | "opening" | "on" | "failed")
	local why = ui.use_state(nil :: string?)
	local full = ui.use_state(false)
	local awake = ui.use_state(true)
	-- (Which page is up, 0 for none: state doesn't hold the web view itself.)
	local page_up = ui.use_state(0)
	local web: any = nil
	local waited = ui.use_state(false)
	-- The page the web view has, whether it has said it is there, and what it is to play.
	local address: string? = nil
	local there = false
	local what: { [string]: any }? = nil
	local live: { token: string, stop: (token: string) -> () }? = nil
	local turn = 0
	local ours, filled = false, false

	local function run(call: string, ...: any)
		local w = web
		if not w or not there then
			return
		end
		local args = {}
		for i = 1, select("#", ...) do
			table.insert(args, ui.json.encode((select(i, ...))))
		end
		w:run(`player.{call}({table.concat(args, ", ")})`)
	end

	local function release()
		local was = live
		live = nil
		if was then
			was.stop(was.token)
		end
	end
	local function set_full(on: boolean)
		if full:peek() == on then
			return
		end
		full:set(on)
		if on then
			ours = window_is("full_screen") ~= true
			filled = not ours
			if ours then
				M.full_screen(true)
			end
		elseif ours then
			ours = false
			M.full_screen(false)
		end
		run("fullscreen", on)
	end
	local function drop_page()
		local w = web
		address, there = nil, false
		if not w then
			return
		end
		web = nil
		page_up:set(0)
		pcall(function()
			w:blur()
		end)
		pcall(function()
			w:close()
		end)
		o.left()
	end
	local function finish()
		turn += 1
		what = nil
		run("stop")
		release()
		drop_page()
		set_full(false)
		ui.batch(function()
			phase:set("idle")
			why:set(nil)
			awake:set(true)
		end)
	end
	local function fail(reason: string?)
		turn += 1
		what = nil
		release()
		drop_page()
		ui.batch(function()
			phase:set("failed")
			why:set(reason)
			awake:set(true)
		end)
	end

	local function tell()
		if what then
			run("load", what)
			run("fullscreen", full:peek())
			phase:set("on")
			if web then
				web:focus()
			end
		end
	end
	local function show(page: string)
		if web and address == page then
			if there then
				tell()
			end
			return
		end
		drop_page()
		serial += 1
		local ok, made = pcall(M.web, `video-player-{serial}`, {
			transparent = true,
			messages = true,
			new_windows = false,
			-- (Its own, so its browser is its own too, and may start with its sound on:
			-- src/video_player.rs `autoplay`. Nothing is served under it.)
			schemes = {
				["zeron-player"] = function(): any
					return nil
				end,
			},
		})
		if not ok or not made then
			fail(nil)
			return
		end
		address = page
		pcall(function()
			made:set_navigation_policy(function(nav: any): boolean
				return nav.url == page
			end)
		end)
		web = made
		page_up:set(serial)
		made:load(page)
		local mine = turn
		ui.after(M.PATIENCE, function()
			if mine == turn and not there then
				fail(locale.s("ds.video_player.no_page"))
			end
		end)
	end
	local function begin(s: Shown, at: number?)
		turn += 1
		local mine = turn
		what = nil
		run("stop")
		release()
		ui.batch(function()
			phase:set("opening")
			why:set(nil)
			awake:set(true)
			waited:set(false)
		end)
		ui.after(300, function()
			if mine == turn then
				waited:set(true)
			end
		end)
		local ok, promise = pcall(s.video.play)
		if not ok or not promise then
			fail(if ok then nil else plain(promise))
			return
		end
		promise:after(function(got: any)
			if mine ~= turn or type(got) ~= "table" or type(got.page) ~= "string" then
				if type(got) == "table" and got.token then
					s.video.stop(got.token)
				end
				if mine == turn then
					fail(nil)
				end
				return
			end
			live = { token = got.token, stop = s.video.stop }
			local sound = SOUND:peek()
			what = {
				src = got.src,
				status = got.status,
				name = s.name,
				w = s.w,
				h = s.h,
				duration = if s.video.duration_ms then s.video.duration_ms / 1000 else nil,
				at = at,
				autoplay = true,
				volume = sound.volume,
				muted = sound.muted,
				rate = sound.rate,
				prev = s.prev,
				next = s.next,
				system = true,
				words = words(),
				theme = theme(),
			}
			show(got.page)
		end, function(err: any)
			if mine == turn then
				fail(plain(err))
			end
		end)
	end

	local function open_system()
		local s = o.shown()
		if not s then
			return
		end
		local mine = turn
		run("system", "start")
		local function failed(err: any)
			local reason = plain(err)
			if mine == turn and there then
				run("system", "failed", reason or "")
			else
				toast.show { title = locale.s("ds.video_player.system_failed"), body = reason, tone = "danger" }
			end
		end
		local ok, promise = pcall(s.video.open_system)
		if not ok or not promise then
			failed(if ok then nil else promise)
			return
		end
		promise:after(function()
			if mine == turn then
				run("system", "done")
			end
		end, failed)
	end

	local function heard(value: any, origin: string, main_frame: boolean)
		-- (The page is the app's own; anything else that got to speak isn't listened to.)
		if not main_frame or type(value) ~= "table" or not address or string.sub(address, 1, #origin + 1) ~= origin .. "/" then
			return
		end
		local function number(name: string): number?
			local v = value[name]
			return if type(v) == "number" and v == v and math.abs(v) < 1e9 then v else nil
		end
		local kind = value.type
		local s = o.shown()
		if kind == "ready" then
			there = true
			tell()
		elseif kind == "size" then
			local w, h = number("w"), number("h")
			if s and w and h and w > 0 and h > 0 then
				o.sized(s.video.path, w, h)
			end
		elseif kind == "controls" then
			awake:set(value.on == true)
		elseif kind == "fullscreen" then
			set_full(value.on == true)
		elseif kind == "sound" then
			SOUND:set {
				volume = math.clamp(number("volume") or 1, 0, 1),
				muted = value.muted == true,
				rate = math.clamp(number("rate") or 1, 0.25, 4),
			}
		elseif kind == "go" then
			o.go(if (number("by") or 1) < 0 then -1 else 1)
		elseif kind == "system" then
			open_system()
		elseif kind == "retry" then
			if s then
				begin(s, number("at"))
			end
		elseif kind == "close" then
			o.close()
		end
	end

	local playing: string? = nil
	ui.effect(function()
		local s = o.shown()
		local path = if s then s.video.path else nil
		if path ~= playing then
			playing = path
			if s then
				begin(s)
			else
				finish()
			end
		elseif s then
			run("others", { prev = s.prev, next = s.next })
		end
	end)
	ui.effect(function()
		ui.theme.current:get()
		run("theme", theme())
	end)
	-- Nobody watches a window that doesn't show.
	ui.effect(function()
		if window_is("shown") == false or ui.shared("window_minimized", false):get() then
			run("pause")
		end
	end)
	-- The window left full screen by itself (its own key, the system): so does the player.
	ui.effect(function()
		local on = window_is("full_screen")
		if on == true then
			filled = true
		elseif on == false and filled and full:peek() then
			filled, ours = false, false
			full:set(false)
			run("fullscreen", false)
		end
	end)
	ui.on_cleanup(finish)

	local function key(e: KeyEvent): boolean
		if e.cmd or e.ctrl or e.alt then
			return false
		end
		local name = if #e.key == 1 then string.lower(e.key) else e.key
		if name == "Escape" and full:peek() then
			set_full(false)
			return true
		end
		if name == "PageUp" or name == "PageDown" then
			o.go(if name == "PageUp" then -1 else 1)
			return true
		end
		if KEYS[name] then
			run("key", name)
			return true
		end
		return false
	end

	local function placed(props: { [any]: any }): { [any]: any }
		props.absolute = true
		props.left = function(): number
			return if full:get() then 0 else o.box().x
		end
		props.top = function(): number
			return if full:get() then 0 else o.box().y
		end
		props.w = function(): number
			return if full:get() then o.window().width else math.max(1, o.box().w)
		end
		props.h = function(): number
			return if full:get() then o.window().height else math.max(1, o.box().h)
		end
		return props
	end
	local function view(): Node
		return ui.div {
			absolute = true,
			left = 0,
			top = 0,
			right = 0,
			bottom = 0,
			pointer_events = "none",
			ui.presence(function(): string?
				local up = page_up:get()
				return if o.up() and up > 0 then `page-{up}` else nil
			end, function(_page: string): Node
				return M.page(placed {
					id = "video-player-page",
					label = locale.t("ds.video_player.player"),
					web = web,
					pointer_events = "auto",
					on_message = heard,
					on_error = function(_url: string, reason: string)
						fail(plain(reason))
					end,
				})
			end, { absolute = true, left = 0, top = 0, right = 0, bottom = 0, pointer_events = "none" }),
			ui.show(
				function(): boolean
					return phase:get() == "opening" and waited:get() and o.up()
				end,
				ui.column(placed {
					items = "center",
					justify = "center",
					pointer_events = "none",
					ui.row(glass.style({
						role = "status",
						label = locale.t("ds.video_player.loading_plain"),
						w = 38,
						h = 38,
						items = "center",
						justify = "center",
						rounded = "$radius.full",
						status.Spinner { size = 18, ink = "$text.primary" },
					}, "island")),
				})
			),
			ui.show(
				function(): boolean
					return phase:get() == "failed" and o.up()
				end,
				ui.column(placed {
					items = "center",
					justify = "center",
					pointer_events = "none",
					ui.column(glass.style({
						class = "video-failed",
						role = "alert",
						w = 348,
						max_w = "100%",
						p = "$space.5",
						gap = "$space.1",
						items = "center",
						pointer_events = "auto",
						ui.div { color = "$text.secondary", mb = "$space.1", Icon { name = "info-circle", size = 22 } },
						ui.text {
							locale.t("ds.video_player.failed"),
							text_size = "$font.size.lg",
							weight = "$font.weight.semibold",
							color = "$text.primary",
						},
						ui.text {
							function(): string
								return why:get() or locale.s("ds.video_player.failed_why")
							end,
							literal = true,
							align = "center",
							text_size = "$font.size.md",
							color = "$text.secondary",
						},
						ui.row {
							mt = "$space.3",
							gap = "$space.2",
							flex_wrap = true,
							justify = "center",
							Button {
								tone = "secondary",
								size = "sm",
								label = locale.t("ds.video_player.open_system"),
								on_click = open_system,
							},
							Button {
								tone = "primary",
								size = "sm",
								label = locale.t("ds.video_player.retry"),
								on_click = function()
									local s = o.shown()
									if s then
										begin(s)
									end
								end,
							},
						},
					}, "menu")),
				})
			),
		}
	end

	return {
		full = function(): boolean
			return full:get()
		end,
		awake = function(): boolean
			return awake:get()
		end,
		key = key,
		leave_full = function()
			set_full(false)
		end,
		open_system = open_system,
		view = view,
	}
end

-- A play button as the cards and the player have it, `size` across.
function M.PlayMark(size: number): Node
	return ui.row(glass.style({
		w = size,
		h = size,
		shrink = 0,
		items = "center",
		justify = "center",
		rounded = "$radius.full",
		color = "$text.primary",
		pointer_events = "none",
		-- (A triangle looks centred a little right of where it is.)
		ui.div { pl = "$zeron.space.hair", Icon { name = "action-play", size = math.floor(size * 0.42) } },
	}, "island"))
end

return M
