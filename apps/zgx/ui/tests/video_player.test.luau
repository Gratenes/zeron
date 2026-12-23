local FADE, PHONE = "fade.jpg", "phone.jpg"

local function chat(set: { [string]: any }?): any
	local app = mount("video_player_fixture.luau")
	app:resize(900, 1500)
	for k, v in set or {} do
		app:set_state(k, v)
	end
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

local function box(app: any, label: string): { x: number, y: number, w: number, h: number }
	for line in app:tree():gmatch("[^\n]+") do
		if line:find(label, 1, true) then
			local x, y, w, h = line:match("(%-?[%d.]+),(%-?[%d.]+) ([%d.]+)x([%d.]+)")
			if x then
				return { x = tonumber(x) :: number, y = tonumber(y) :: number, w = tonumber(w) :: number, h = tonumber(h) :: number }
			end
		end
	end
	error(`no {label} in\n{app:tree()}`)
end

local function card_of(app: any, name: string): { x: number, y: number, w: number, h: number }
	return box(app, `button "Play {name}"`)
end
local function told(app: any): string
	return app:state("test_video_told")
end
local function asked(app: any): string
	return app:state("test_video_asked")
end
local function count(text: string, what: string): number
	local n, at = 0, 1
	while true do
		local from, to = text:find(what, at, true)
		if not from or not to then
			return n
		end
		n, at = n + 1, to + 1
	end
end
local function play(app: any, name: string)
	app:click(`role:button "Play {name}"`)
	app:frames(90)
	expect(app:error()).to_be_nil()
end
local function says(app: any, value: any)
	app:set_state("test_video_says", value)
	app:frames(30)
	expect(app:error()).to_be_nil()
end
local function viewer_open(app: any): boolean
	-- (A state is named by its file's path as the system writes it: Windows its own way.)
	for _, name in { "ds/lightbox.luau::open", "ds\\lightbox.luau::open" } do
		local there, open = pcall(function(): any
			return app:state(name)
		end)
		if there then
			return open ~= nil
		end
	end
	error("no viewer's state")
end

test("a shown video is a card the message's whole width in its own shape, naming its length and size", function()
	local app = chat()
	local card = card_of(app, FADE)
	expect(card.w > 640).to_be(true)
	expect(math.abs(card.w / card.h - 868 / 617) < 0.02 or math.abs(card.h - 460) < 1.5).to_be(true)
	expect(app:has('"0:04 · 2.0 MB"')).to_be(true)
end)

test("a shown video taller than it is wide keeps to the card's height", function()
	local app = chat()
	local card = card_of(app, PHONE)
	expect(math.abs(card.w - card_of(app, FADE).w) < 1).to_be(true)
	expect(math.abs(card.h - 460) < 1.5).to_be(true)
	expect(app:has('"1:05 · 500 KB"')).to_be(true)
end)

test("a shown video plays here when its card is clicked, in the viewer, over its poster", function()
	local app = chat()
	play(app, FADE)
	expect(asked(app)).to_be("play /host/uploads/img_b-video.mp4 2097152\n")
	expect(count(told(app), "load http://127.0.0.1:4711/page/")).to_be(1)
	expect(told(app)).to_contain("player.load(")
	expect(told(app)).to_contain('"src":"/v/t1"')
	expect(told(app)).to_contain('"autoplay":true')
	expect(told(app)).to_contain("focus")
	local page = box(app, "The page")
	expect(page.w > 800 and page.h > 500).to_be(true)
	expect(app:has('"fade.jpg"')).to_be(true)
end)

test("a shown video's viewer goes through all the chat shows, in order, one video at a time", function()
	local app = chat()
	play(app, FADE)
	expect(app:has('"3 of 4"')).to_be(true)
	app:key("PageDown")
	app:frames(60)
	expect(app:has('"4 of 4"')).to_be(true)
	expect(asked(app)).to_be("play /host/uploads/img_b-video.mp4 2097152\nstop t1\nplay /host/uploads/img_tall-video.mp4 512000\n")
	-- (The same page goes on to it.)
	expect(count(told(app), "load http")).to_be(1)
	expect(told(app)).to_contain('"src":"/v/t2"')
	says(app, { type = "go", by = -1 })
	expect(app:has('"3 of 4"')).to_be(true)
	expect(asked(app)).to_contain("stop t2\nplay /host/uploads/img_b-video.mp4 2097152\n")
	app:key("PageUp")
	app:frames(60)
	expect(app:has('"2 of 4"')).to_be(true)
	expect(asked(app)).to_contain("stop t3\n")
	expect(count(told(app), "closed")).to_be(1)
	expect(app:has('"The page"')).to_be(false)
	-- (A picture has the arrows; the message's own is before it.)
	app:key("ArrowLeft")
	app:frames(60)
	expect(app:has('"1 of 4"')).to_be(true)
	expect(app:has('"before.png"')).to_be(true)
	expect(count(asked(app), "play ")).to_be(3)
end)

test("a shown video stops, its page gone, as the viewer closes", function()
	local app = chat()
	play(app, FADE)
	app:key("Escape")
	app:frames(120)
	expect(viewer_open(app)).to_be(false)
	expect(asked(app)).to_contain("stop t1\n")
	expect(told(app)).to_contain("closed")
	play(app, FADE)
	says(app, { type = "close" })
	app:frames(120)
	expect(viewer_open(app)).to_be(false)
	expect(asked(app)).to_contain("stop t2\n")
	expect(count(told(app), "closed")).to_be(2)
end)

test("a shown video stops as another chat comes", function()
	local app = chat()
	play(app, FADE)
	app:command("test.video_other_chat")
	app:frames(120)
	expect(app:error()).to_be_nil()
	expect(viewer_open(app)).to_be(false)
	expect(asked(app)).to_contain("stop t1\n")
	expect(told(app)).to_contain("closed")
end)

test("a shown video closed before it could start is given back when it does", function()
	local app = chat { test_video_outcome = "pending" }
	play(app, FADE)
	expect(app:has('"The page"')).to_be(false)
	expect(app:has('"Loading the video"')).to_be(true)
	app:key("Escape")
	app:frames(120)
	app:command("test.video_answers")
	app:frames(30)
	expect(asked(app)).to_be("play /host/uploads/img_b-video.mp4 2097152\nstop t1\n")
	expect(told(app)).to_be("")
end)

test("a shown video that won't open says why, and offers another try and the system player", function()
	local app = chat { test_video_outcome = "fail" }
	play(app, FADE)
	expect(app:has('"the video is gone"')).to_be(true)
	app:click(`.video-failed >> role:button "Open in System Player"`)
	app:frames(20)
	expect(asked(app)).to_contain("system /host/uploads/img_b-video.mp4 2097152\n")
	app:set_state("test_video_outcome", "ok")
	app:click('role:button "Try again"')
	app:frames(60)
	expect(app:has('"the video is gone"')).to_be(false)
	expect(app:has('"The page"')).to_be(true)
	expect(told(app)).to_contain('"src":"/v/t1"')
end)

test("a shown video whose page never comes says so", function()
	local app = chat { test_video_comes = false }
	app:command("test.video_no_patience")
	play(app, FADE)
	app:frames(60)
	expect(app:has('"The page"')).to_be(false)
	expect(app:has('role:button "Try again"')).to_be(true)
	expect(asked(app)).to_contain("stop t1\n")
end)

test("a shown video the page can't play goes to the system player, and the page hears how it went", function()
	local app = chat()
	play(app, FADE)
	says(app, { type = "system" })
	expect(asked(app)).to_contain("system /host/uploads/img_b-video.mp4 2097152\n")
	expect(told(app)).to_contain('player.system("start")\nplayer.system("done")\n')
	app:set_state("test_video_system", "fail")
	says(app, { type = "system", again = true })
	expect(told(app)).to_contain('player.system("failed", "the video is gone")\n')
end)

test("a shown video fills the window, and Escape leaves that before it closes", function()
	local app = chat()
	play(app, FADE)
	says(app, { type = "fullscreen", on = true })
	expect(told(app)).to_contain("window true\n")
	local page = box(app, "The page")
	expect(page.x == 0 and page.y == 0 and page.w == 900 and page.h == 1500).to_be(true)
	expect(app:has('"3 of 4"')).to_be(false)
	app:key("Escape")
	app:frames(30)
	expect(told(app)).to_contain("window false\n")
	expect(viewer_open(app)).to_be(true)
	expect(app:has('"3 of 4"')).to_be(true)
	expect(box(app, "The page").h < 1500).to_be(true)
end)

test("a shown video has the keys while the viewer is up, and none of them once it isn't", function()
	local app = chat()
	play(app, FADE)
	app:key("space")
	app:key("ArrowLeft")
	app:key("m")
	app:frames(5)
	expect(told(app)).to_contain('player.key(" ")\nplayer.key("ArrowLeft")\nplayer.key("m")\n')
	expect(app:has('"3 of 4"')).to_be(true)
	app:key("Escape")
	app:frames(120)
	local before = told(app)
	app:type('role:textbox "Message"', "m k")
	app:frames(5)
	expect(app:state("test_video_draft")).to_be("m k")
	expect(told(app)).to_be(before)
end)

test("a shown video is as loud and as fast as the last one was", function()
	local app = chat()
	play(app, FADE)
	says(app, { type = "sound", volume = 0.4, muted = true, rate = 1.5 })
	app:key("PageDown")
	app:frames(60)
	local last = told(app):match(".*(player%.load%b())") or ""
	expect(last).to_contain('"volume":0.4')
	expect(last).to_contain('"muted":true')
	expect(last).to_contain('"rate":1.5')
end)

test("a shown video's page is the only one listened to", function()
	local app = chat { test_video_origin = "http://127.0.0.1:47" }
	play(app, FADE)
	says(app, { type = "close" })
	expect(viewer_open(app)).to_be(true)
	says(app, { type = "system" })
	expect(count(asked(app), "system ")).to_be(0)
end)
