local M = {}

export type Reset = { id: string, title: string, scope: string?, expires: number? }
export type ResetWord = { state: string, why: string? }
export type Account = {
	id: string,
	email: string,
	plan: string,
	session: number,
	week: number,
	active: boolean,
	session_resets: number?,
	week_resets: number?,
	banked: number?,
	resets: { Reset }?,
	reset: ResetWord?,
	switchable: boolean?,
	provider: string?,
}
export type Group = {
	id: string,
	name: string,
	accounts: { Account },
	login: string?,
	key: string?,
	hint: string?,
	read_only: boolean?,
}
export type Agent = {
	id: string,
	name: string,
	mark: string?,
	icon: string?,
	installed: boolean,
	can_install: boolean,
	enabled: boolean,
	version: string?,
	installing: boolean,
	login: string,
	accounts: { Account },
	groups: { Group }?,
	login_for: string?,
	can_add: boolean?,
	cloud_note: string?,
}
export type Now = { state: string, list: { Agent }, target: string?}

M.now = ui.shared("agents", { state = "looking", list = {} } :: Now)

local function quietly(): (any) -> ()
	return function() end
end

function M.target(device: string?)
	ui.invoke("agents.target", device or "")
end

function M.load()
	ui.invoke("agents.load")
end

function M.sign_in(id: string)
	ui.call("agents.sign_in", id):after(function() end, quietly())
end

function M.sign_in_to(id: string, provider: string)
	ui.call("agents.sign_in", { id = id, provider = provider }):after(function() end, quietly())
end

function M.add_key(id: string, provider: string, key: string, name: string?, base_url: string?): any
	return ui.call("agents.add_key", { id = id, provider = provider, key = key, name = name or "", baseUrl = base_url or "" })
end

function M.rename(id: string, account: string, name: string): any
	return ui.call("agents.rename", { id = id, account = account, name = name })
end

M.key_request = ui.state("agents_key_request", "")

function M.retry(a: Agent)
	if a.login_for then
		M.sign_in_to(a.id, a.login_for)
	else
		M.sign_in(a.id)
	end
end

function M.cancel(id: string)
	ui.invoke("agents.cancel", id)
end

function M.sign_in_with(id: string, method: string)
	ui.call("agents.sign_in", { id = id, method = method }):after(function() end, quietly())
end

function M.set_key(id: string, var: string, value: string)
	ui.call("agents.set_key", { id = id, var = var, value = value }):after(function() end, quietly())
end

function M.sign_out(id: string)
	ui.call("agents.sign_out", id):after(function() end, quietly())
end

function M.open_page(id: string)
	ui.invoke("agents.open_page", id)
end

function M.complete(id: string, code: string)
	ui.call("agents.complete", { id = id, code = code }):after(function() end, quietly())
end

function M.dismiss(id: string)
	ui.invoke("agents.dismiss", id)
end

function M.set_enabled(id: string, on: boolean)
	ui.call("agents.set_enabled", { id = id, enabled = on }):after(function() end, quietly())
end

function M.switch(id: string, account: string): any
	return ui.call("agents.switch", { id = id, account = account })
end

M.on_device = ui.shared("agents.on_device", {} :: { [string]: { [string]: { any } } })

M.logins = ui.shared("agents.logins", {} :: { [string]: { [string]: { name: string, login: string?, key: string? } } })

function M.watch_device(key: string)
	pcall(ui.invoke, "agents.watch_device", key)
end

function M.refresh_device(key: string)
	pcall(ui.invoke, "agents.refresh_device", key)
end

-- Each chat's account pin on each device, as the engine said it: `{ [device]
-- = { ["<chat>:<harness>"] = { account?, by_user } } }` (no account:
-- automatic). One missing: not asked yet, or an engine that doesn't know
-- pins, so the composer chooses for the device.
M.chat_pins = ui.shared("agents.chat_pins", {} :: { [string]: { [string]: { account: string?, by_user: boolean } } })

-- When each chat's turn a usage limit stopped resumes by itself (epoch ms),
-- by device ("": this one's) then chat. None: it won't (or not asked yet).
M.limit_resumes = ui.shared("agents.limit_resumes", {} :: { [string]: { [string]: number } })

-- Whether a chat's stopped turn resumes by itself, asked again (a turn's end
-- sets or clears it).
function M.watch_resume(key: string, chat: string)
	pcall(ui.invoke, "agents.watch_resume", { device = key, chat = chat })
end

-- It won't: the stopped turn stays as it ended.
function M.cancel_resume(key: string, chat: string)
	pcall(ui.invoke, "agents.cancel_resume", { device = key, chat = chat })
end

-- A chat's pin, on first sight (a composer in it).
function M.watch_chat(key: string, chat: string, harness: string)
	pcall(ui.invoke, "agents.watch_chat", { device = key, chat = chat, harness = harness })
end

-- Its pin again (the panel opening).
function M.refresh_chat(key: string, chat: string, harness: string)
	pcall(ui.invoke, "agents.refresh_chat", { device = key, chat = chat, harness = harness })
end

-- That chat runs on that account from its next turn (the person's choice,
-- which plugins leave be), or with none, automatic: a promise, rejecting
-- with why not (the engine's words, or "offline").
function M.pin_chat(key: string, chat: string, harness: string, account: string?): any
	return ui.call("agents.pin_chat", { device = key, chat = chat, harness = harness, account = account })
end

-- That account in use on the device: a promise, rejecting with why not.
function M.switch_on(key: string, id: string, account: string): any
	return ui.call("agents.switch_on", { device = key, id = id, account = account })
end

function M.remove(id: string, account: string)
	ui.call("agents.remove", { id = id, account = account }):after(function() end, quietly())
end

function M.install(id: string)
	ui.call("agents.install", id):after(function() end, quietly())
end

function M.use_reset(account: string, credit: string)
	ui.call("agents.use_reset", { account = account, credit = credit }):after(function() end, quietly())
end

function M.dismiss_reset(account: string)
	ui.invoke("agents.dismiss_reset", account)
end

return M
