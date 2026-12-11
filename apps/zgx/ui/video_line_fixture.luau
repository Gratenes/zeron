-- Fork (inline video): a reply showing a video, whose line opens it in the system player.
ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local T = require("@ds/transcript")
local ReplyImages = require("@app/screens/chat/reply_images")

local played = ui.state("test_video_played", "")
local outcome = ui.state("test_video_outcome", "ok")

local sent = ReplyImages.for_attachments(function(): any
	return { id = "chat-1", device = "far", here = "mac" }
end, function(_target: any, _path: string): any
	return {
		after = function(_self: any, ok: (any) -> (), _bad: (any) -> ())
			ok({ src = "assets/composer/shell.png" })
		end,
	}
end)
sent.play = function(path: string, bytes: number?): any
	played:set(played:peek() .. `{path}|{bytes}\n`)
	return {
		after = function(_self: any, ok: (any) -> (), bad: (any) -> ())
			local o = outcome:peek()
			if o == "fail" then
				bad("ReadChatVideoRange: the video is gone")
			elseif o == "ok" then
				ok("opened")
			end
		end,
	}
end

local messages = ui.state("test_video_messages", {
	{ id = "u1", role = "user", text = "Record the fade." },
	{
		id = "a1",
		role = "assistant",
		text = "",
		blocks = {
			{
				id = "v1",
				kind = "images",
				images = {
					{
						id = "v1",
						path = "/host/uploads/img_a-image.jpg",
						name = "fade.jpg",
						video = { path = "/host/uploads/img_a-video.mp4", mime = "video/mp4", bytes = 2097152, duration_ms = 4000 },
					},
				},
			},
		},
	},
})

local Page = ui.component(function(): Node
	return ui.column {
		w_full = true,
		h_full = true,
		T.Transcript { messages = messages, sent_pictures = sent },
	}
end)

return Page {}
