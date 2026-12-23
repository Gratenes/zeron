-- Fork (inline video): a chat that shows pictures and videos, and the viewer playing them. The
-- player's page is a stand-in: what it is told is kept, and it says what a test has it say.
ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local T = require("@ds/transcript")
local ReplyImages = require("@app/screens/chat/reply_images")
local VideoPlayer = require("@ds/video_player")

local ORIGIN = "http://127.0.0.1:4711"

-- "ok" | "fail" | "pending" (until `test.video_answers`), and the same for the system player.
local outcome = ui.state("test_video_outcome", "ok")
local system = ui.state("test_video_system", "ok")
-- What was asked of the host, and what the page was told, a line each.
local asked = ui.state("test_video_asked", "")
local told = ui.state("test_video_told", "")
-- Whether the page comes, whose it says it is, and what it says next.
local comes = ui.state("test_video_comes", true)
local origin = ui.state("test_video_origin", ORIGIN)
local says = ui.state("test_video_says", nil :: any)

local waiting: { () -> () } = {}
ui.command {
	id = "test.video_answers",
	title = "Answer",
	run = function()
		local now = waiting
		waiting = {}
		for _, go in now do
			go()
		end
	end,
}

local count = 0
local function ask(what: string, how: any, answer: () -> any): (path: string, bytes: number?) -> any
	return function(path: string, bytes: number?): any
		asked:set(asked:peek() .. `{what} {path} {bytes}\n`)
		return {
			after = function(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
				local o = how:peek()
				if o == "fail" then
					if bad then
						bad("ReadChatVideoRange: the video is gone")
					end
				elseif o == "ok" then
					if ok then
						ok(answer())
					end
				else
					table.insert(waiting, function()
						if ok then
							ok(answer())
						end
					end)
				end
			end,
		}
	end
end

local sent = ReplyImages.for_attachments(function(): any
	return { id = "chat-1", device = "far", here = "mac" }
end, function(_target: any, path: string): any
	return {
		after = function(_self: any, ok: (any) -> (), _bad: (any) -> ())
			ok({ src = if string.find(path, "tall", 1, true) then "assets/lightbox/tall.png" else "assets/composer/shell.png" })
		end,
	}
end)
sent.play = ask("play", outcome, function(): any
	count += 1
	return { page = `{ORIGIN}/page/`, token = `t{count}`, src = `/v/t{count}`, status = `/s/t{count}` }
end)
sent.open_system = ask("system", system, function(): any
	return "opened"
end)
sent.stop = function(token: string)
	asked:set(asked:peek() .. `stop {token}\n`)
end

local function tell(line: string)
	told:set(told:peek() .. line .. "\n")
end
VideoPlayer.web = function(_id: string, _options: any): any
	return {
		load = function(_self: any, url: string)
			tell(`load {url}`)
		end,
		run = function(_self: any, code: string)
			tell(code)
		end,
		focus = function()
			tell("focus")
		end,
		blur = function() end,
		close = function()
			tell("closed")
		end,
		set_navigation_policy = function() end,
	}
end
VideoPlayer.page = ui.component(function(props: any): Node
	ui.effect(function()
		if comes:get() then
			ui.after(1, function()
				props.on_message({ type = "ready" }, ORIGIN, true)
			end)
		end
	end)
	ui.effect(function()
		local value = says:get()
		if value then
			ui.after(1, function()
				props.on_message(value, origin:peek(), true)
			end)
		end
	end)
	return ui.div {
		id = props.id,
		role = "group",
		label = "The page",
		absolute = true,
		left = props.left,
		top = props.top,
		w = props.w,
		h = props.h,
		pointer_events = "none",
	}
end)
VideoPlayer.full_screen = function(on: boolean)
	tell(`window {on}`)
end
ui.command {
	id = "test.video_no_patience",
	title = "No patience",
	run = function()
		VideoPlayer.PATIENCE = 400
	end,
}

local function picture(id: string, name: string): any
	return { id = id, path = `/host/uploads/{id}-image.jpg`, name = name }
end
local function video(id: string, name: string, ms: number, bytes: number): any
	local it = picture(id, name)
	it.video = { path = `/host/uploads/{id}-video.mp4`, mime = "video/mp4", bytes = bytes, duration_ms = ms }
	return it
end

local CHAT: { any } = {
	{
		id = "u1",
		role = "user",
		text = "Record the fade.",
		attachments = { { kind = "image", src = "/host/uploads/before.png", name = "before.png" } },
	},
	{
		id = "a1",
		role = "assistant",
		text = "",
		blocks = {
			{ id = "t1", kind = "text", text = "Here it is." },
			{
				id = "v1",
				kind = "images",
				images = {
					picture("img_a", "still.jpg"),
					video("img_b", "fade.jpg", 4000, 2097152),
					video("img_tall", "phone.jpg", 65000, 512000),
				},
			},
		},
	},
}
local messages = ui.state("test_video_messages", CHAT)
local session = ui.state("test_video_session", "chat-1")
ui.command {
	id = "test.video_other_chat",
	title = "Another chat",
	run = function()
		ui.batch(function()
			session:set("chat-2")
			messages:set({ { id = "u9", role = "user", text = "Something else." } })
		end)
	end,
}

local draft = ui.state("test_video_draft", "")
local Page = ui.component(function(): Node
	return ui.column {
		w_full = true,
		h_full = true,
		ui.div { grow = true, min_h = 0, w_full = true, T.Transcript { messages = messages, session = session, sent_pictures = sent } },
		ui.input { value = draft, label = "Message", h = 32 },
		ds.toast.Host {},
	}
end)

return Page {}
