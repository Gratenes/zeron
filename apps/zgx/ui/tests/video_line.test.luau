local function open(outcome: string): any
	local app = mount("video_line_fixture.luau")
	app:resize(900, 900)
	app:set_state("test_video_outcome", outcome)
	app:frames(20)
	expect(app:error()).to_be_nil()
	return app
end

test("a shown video has a line under its poster that opens it, naming its length and size", function()
	local app = open("ok")
	expect(app:has('"Play video · 0:04 · 2.0 MB"')).to_be(true)
	app:click('"Play video · 0:04 · 2.0 MB"')
	app:frames(10)
	expect(app:state("test_video_played")).to_be("/host/uploads/img_a-video.mp4|2097152\n")
	expect(app:has('"Play video · 0:04 · 2.0 MB"')).to_be(true)
end)

test("a shown video's line ignores a second click while fetching, and a failure says why", function()
	local app = open("pending")
	app:click('"Play video · 0:04 · 2.0 MB"')
	app:frames(10)
	expect(app:has('"Fetching video… · 0:04 · 2.0 MB"')).to_be(true)
	app:click('"Fetching video… · 0:04 · 2.0 MB"')
	app:frames(10)
	expect(app:state("test_video_played")).to_be("/host/uploads/img_a-video.mp4|2097152\n")

	local failing = open("fail")
	failing:set_state("test_video_played", "")
	failing:click('"Play video · 0:04 · 2.0 MB"')
	failing:frames(10)
	expect(failing:error()).to_be_nil()
	expect(failing:tree():find("Couldn't open the video", 1, true) ~= nil).to_be(true)
end)
