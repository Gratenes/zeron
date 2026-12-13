-- Chats in windows of their own, as a browser's tabs torn off its window: each
-- window has tabs of its own along its top (a chat each), the one chosen showing
-- below, its transcript and its composer (screens/chat/lane_tab, a lane the host
-- watches as the main window's split panes are: `win-<chat>`). A chat is in one
-- place at most: the main window's tabs (shell/split) or one of these.
--
-- A tab of the main window goes to one of these with its menu's Move to New Window
-- (shell/session_tabs `move_out`), a sidebar row with Open in New Window. Dragged, as
-- a browser's tabs: a tab let go past every window is torn off, a window of its own
-- under the pointer where the tab was held (`on_drag_outside`); dropped on a window's
-- strip it joins that window's tabs (the main window's, or one of these); a window's
-- only tab moves its window instead (`drag_moves_window`) and merges where it's let
-- go on a strip, its window closing.
--
-- Opening a chat in the main window that's in one of these (the sidebar, ⌘1…9) brings
-- that window to the front, its tab chosen (`route.elsewhere`); asked for in a tab of
-- the main window (Open in New Tab), it leaves its window for the main window's tabs.
--
-- Kept across launches (`shell_windows`): each window reopens where it was left
-- (zgx's `frame_autosave`, the host's chat_windows.rs). Closing one closes its tabs,
-- remembered for Reopen Closed Tab (⌘⇧T). Quitting, or the main window closing,
-- keeps them for the next launch.
--
--   windows.list                  State<{ Item }> (persisted)
--   windows.open(chats, front?, opts?)  a new window holding `chats`, `front` chosen;
--                                 its key. `opts.under_pointer`: where it opens,
--                                 as `on_drag_outside`'s grab
--   windows.open_chat(id, opts?)  one chat in a new window, out of the main window's
--                                 tabs (the main window showing the tab beside it)
--   windows.where(id)             the key of the window a chat is in, or nil (tracked)
--   windows.choose(key, id)       a window's tab chosen
--   windows.close_tab(key, id)    a window's tab closed (its window with its last)
--   windows.to_main(key, id)      a window's tab back to the main window's tabs, shown
--   windows.adopt(chats, key, front?, before?)  chats into a window's tabs, out of
--                                 any other of these
--   windows.tab_origin()          where a new window's first tab stands in it
--   windows.focus(key)            a window (or "main") to the front
--   windows.active()              the key of the window of these in front, or nil

local ds = require("@ds")
local ContextMenu = require("@ds/context_menu")
local SessionRow = require("@ds/session_row")
local locale = require("@ds/locale")
local LaneTab = require("@app/screens/chat/lane_tab")
local lanes = require("@app/screens/chat/lanes")
local route = require("@app/screens/shell/route")
local sessions = require("@account/sessions")
local splits = require("@app/screens/shell/split")

local M = {}

-- The host's chat windows are those whose key starts so (src/chat_windows.rs).
M.KEY = "zeron-chat-"

export type Item = { id: string, tabs: { string }, active: string?, under_pointer: { number }? }

M.list = ui.persist("shell_windows", {} :: { Item })

local TITLE_H, TAB_H, TAB_MAX = 38, 28, 200

local function chat_of(id: string): any
	for _, c in sessions.now:get().chats do
		if c.id == id then
			return c
		end
	end
	return nil
end

local function slot_of(chat: string): string
	return `win-{chat}`
end

-- The host stops watching a chat's lane (its tab closed, or its window).
local function release(chat: string)
	lanes.watch(slot_of(chat), nil)
end

local function find(list: { Item }, key: string): (Item?, number?)
	for i, w in list do
		if w.id == key then
			return w, i
		end
	end
	return nil, nil
end

function M.where(id: string): string?
	for _, w in M.list:get() do
		if table.find(w.tabs, id) then
			return w.id
		end
	end
	return nil
end

local function where_now(id: string): string?
	for _, w in M.list:peek() do
		if table.find(w.tabs, id) then
			return w.id
		end
	end
	return nil
end

-- `list` with `chats` out of every window's tabs (a window left with none gone), and
-- a window's chosen tab still one of its tabs.
local function without(list: { Item }, chats: { string }): { Item }
	local out: { Item } = {}
	for _, w in list do
		local tabs: { string } = {}
		for _, t in w.tabs do
			if not table.find(chats, t) then
				table.insert(tabs, t)
			end
		end
		if #tabs > 0 then
			if #tabs == #w.tabs then
				table.insert(out, w)
			else
				local was = table.find(w.tabs, w.active or "") or 1
				local copy = table.clone(w)
				copy.tabs = tabs
				if not w.active or not table.find(tabs, w.active) then
					copy.active = tabs[math.clamp(was, 1, #tabs)]
				end
				table.insert(out, copy)
			end
		end
	end
	return out
end

local function fresh_key(): string
	local id = lanes.new_id()
	return M.KEY .. string.sub(id, 1, 8) .. string.sub(id, 10, 13)
end

-- A window's own state (`win`, from `ui.windows`' build), by key, while it's open.
local wins: { [string]: any } = {}

function M.focus(key: string)
	pcall(ui.invoke, "chat_windows.focus", key)
end

function M.active(): string?
	for key, win in wins do
		if win.active:peek() == true and find(M.list:peek(), key) then
			return key
		end
	end
	return nil
end

function M.open(chats: { string }, front: string?, opts: any?): string
	local key = fresh_key()
	local list = without(M.list:peek(), chats)
	local item: Item = { id = key, tabs = table.clone(chats), active = front or chats[1] }
	if opts and opts.under_pointer then
		item.under_pointer = opts.under_pointer
	end
	table.insert(list, item)
	M.list:set(list)
	return key
end

function M.open_chat(id: string, opts: any?): string?
	if not chat_of(id) then
		return nil
	end
	local there = where_now(id)
	if there then
		local w = find(M.list:peek(), there) :: Item
		if #w.tabs == 1 then
			M.focus(there)
			return there
		end
	end
	if splits.holds(id) then
		local key = splits.current_key()
		if key and table.find(splits.panes(key), id) and #splits.panes(key) == 1 then
			local tabs: any = require("@app/screens/shell/session_tabs")
			tabs.move_out(key, opts)
			return where_now(id)
		end
		splits.take_out({ id })
		if splits.focused:peek() == id then
			route.new_chat()
		end
	end
	return M.open({ id }, id, opts)
end

function M.choose(key: string, id: string)
	local list = M.list:peek()
	local w, i = find(list, key)
	if not w or not i or w.active == id or not table.find(w.tabs, id) then
		return
	end
	local copy = table.clone(list)
	local changed = table.clone(w)
	changed.active = id
	copy[i] = changed
	M.list:set(copy)
end

function M.close_tab(key: string, id: string)
	local w = find(M.list:peek(), key)
	if not w or not table.find(w.tabs, id) then
		return
	end
	release(id)
	splits.remember_closed({ id })
	M.list:set(without(M.list:peek(), { id }))
end

-- The window in front's chosen tab closed (⌘W there): true if one was.
function M.close_active_tab(): boolean
	local key = M.active()
	local w = if key then find(M.list:peek(), key) else nil
	if not key or not w or not w.active then
		return false
	end
	M.close_tab(key, w.active)
	return true
end

-- The window in front's next (or previous) tab chosen: true if it has more than one.
function M.step_tab(by: number): boolean
	local key = M.active()
	local w = if key then find(M.list:peek(), key) else nil
	if not key or not w then
		return false
	end
	if #w.tabs > 1 then
		local at = table.find(w.tabs, w.active or "") or 1
		M.choose(key, w.tabs[(at - 1 + by) % #w.tabs + 1])
	end
	return true
end

function M.to_main(key: string, id: string)
	local w = find(M.list:peek(), key)
	if not w or not table.find(w.tabs, id) then
		return
	end
	release(id)
	M.list:set(without(M.list:peek(), { id }))
	splits.open_in_new_tab(id)
	M.focus("main")
end

-- Chats into window `key`'s tabs, before its tab `before` (else at the end), out of
-- any other of these windows (one left with none closes: a window's only tab dragged
-- onto another's strip merges there); `front` chosen, the window in front.
function M.adopt(chats: { string }, key: string, front: string?, before: string?)
	local list = M.list:peek()
	local target = find(list, key)
	if not target or #chats == 0 then
		return
	end
	local tabs: { string } = {}
	for _, t in target.tabs do
		if not table.find(chats, t) then
			table.insert(tabs, t)
		end
	end
	local at = (if before and not table.find(chats, before) then table.find(tabs, before) else nil) or #tabs + 1
	for i, c in chats do
		table.insert(tabs, at + i - 1, c)
	end
	local out: { Item } = {}
	for _, w in list do
		if w.id == key then
			local copy = table.clone(w)
			copy.tabs = tabs
			copy.active = front or chats[1]
			table.insert(out, copy)
		else
			for _, rest in without({ w }, chats) do
				table.insert(out, rest)
			end
		end
	end
	M.list:set(out)
	M.focus(key)
end

-- Where a new window's first tab stands in it: added to `on_drag_outside`'s grab, a
-- tab torn off stays under the pointer where it was held.
function M.tab_origin(): (number, number)
	local platform = locale.platform()
	return (if platform == "macos" then 84 else 10), (TITLE_H - TAB_H) / 2
end

-- What a window's strip and tabs take: another of these windows' tabs (or its own,
-- moved along it), and the main window's (`session_tab`).
local function droppable(payload: any): boolean
	return type(payload) == "table" and (type(payload.window_tab) == "string" or type(payload.session_tab) == "string")
end
local function dropped(payload: any, key: string, before: string?)
	if type(payload.window_tab) == "string" then
		if payload.window_tab ~= before then
			M.adopt({ payload.window_tab }, key, payload.window_tab, before)
		end
	elseif type(payload.session_tab) == "string" then
		local tabs: any = require("@app/screens/shell/session_tabs")
		tabs.move_out(payload.session_tab, { into = key, before = before })
	end
end

-- A window closed by the person: its tabs closed, remembered for ⌘⇧T.
local function closed(item: any)
	local w = find(M.list:peek(), item.id)
	if not w then
		return
	end
	for _, id in w.tabs do
		release(id)
	end
	splits.remember_closed(w.tabs)
	local list: { Item } = {}
	for _, other in M.list:peek() do
		if other.id ~= w.id then
			table.insert(list, other)
		end
	end
	M.list:set(list)
end

-- Opening a chat in the main window that's in one of these: that window in front,
-- its tab chosen. (Not once the main window's tabs hold it: Open in New Tab.)
route.elsewhere = function(id: string): boolean
	local key = where_now(id)
	if not key or splits.holds(id) then
		return false
	end
	M.choose(key, id)
	M.focus(key)
	return true
end

-- A tab closed brought back (⌘⇧T) while one of these has the keyboard: back in it,
-- as Chrome does. (A split's tab goes back to the main window: these hold chats.)
splits.reopen_elsewhere = function(chats: { string }): boolean
	local key = M.active()
	if not key or #chats ~= 1 then
		return false
	end
	M.adopt(chats, key, chats[1])
	return true
end

-- A chat in the main window's tabs (Open in New Tab, a tab dragged onto its strip)
-- leaves its window. A chat gone (deleted, or archived) leaves its tab. Where it
-- opened (`under_pointer`) is said once: next launch it opens where it was left.
ui.effect(function()
	local list = M.list:get()
	local now = sessions.now:get()
	if now.state ~= "ready" then
		return
	end
	local gone: { string } = {}
	for _, w in list do
		for _, id in w.tabs do
			if splits.holds(id) or not chat_of(id) then
				table.insert(gone, id)
			end
		end
	end
	if #gone > 0 then
		for _, id in gone do
			release(id)
		end
		M.list:set(without(list, gone))
	end
end)

local function title_of(id: string): string
	local c = chat_of(id)
	return if c and c.title and c.title ~= "" then c.title else locale.s("shell.windows.untitled")
end

-- Where a window's buttons are (src/chat_windows.rs tells each): the room its tabs
-- keep from its left and right edges.
local function room(key: string): (number, number)
	local area = ui.shared(`window.{key}.titlebar_area`, nil :: any):get()
	local buttons = ui.shared(`window.{key}.controls`, nil :: any):get()
	if area and buttons then
		if buttons.x >= area.x + area.width - 1 then
			return 10, buttons.width + 12
		end
		return buttons.x + buttons.width + 12, 10
	end
	local platform = locale.platform()
	if platform == "macos" then
		return 84, 10
	elseif platform == "windows" then
		return 10, 150
	end
	return 10, 96
end

local WindowTab = ui.component(function(props: { key: string, chat: string }): Node
	local key, id = props.key, props.chat
	local hovered = ui.use_state(false)
	local function chosen(): boolean
		local w = find(M.list:get(), key)
		return w ~= nil and w.active == id
	end
	local function many(): boolean
		local w = find(M.list:get(), key)
		return w ~= nil and #w.tabs > 1
	end
	return ContextMenu {
		label = ui.t("panel.tab.actions"),
		ring = "$radius.lg",
		shrink = 0,
		items = function(): { any }
			local entries: { any } = {
				{ label = ui.t("shell.windows.move_to_main"):get(), icon = "arrow-up-right", on_select = function()
					M.to_main(key, id)
				end },
			}
			if many() then
				table.insert(entries, { label = ui.t("shell.windows.move_to_new"):get(), icon = "arrow-up-right", on_select = function()
					M.open({ id }, id)
				end })
			end
			table.insert(entries, { separator = true })
			table.insert(entries, { label = ui.t("panel.tab.close"):get(), icon = "close-thin", on_select = function()
				M.close_tab(key, id)
			end })
			return entries
		end,
		ui.row {
			id = `window-tab-{id}`,
			role = "tab",
			label = function(): string
				return title_of(id)
			end,
			selected = chosen,
			h = TAB_H,
			shrink = 0,
			max_w = TAB_MAX,
			pl = ui.raw(10, "a tab's title as far in as the main window's tabs'"),
			pr = "$space.1",
			gap = "$zeron.space.tight",
			items = "center",
			rounded = "$radius.lg",
			cursor = "pointer",
			bg = function(): string
				if chosen() then
					return "$zeron.inset.bg"
				end
				return if hovered:get() then "$hover" else "#00000000"
			end,
			color = function(): string
				return if chosen() or hovered:get() then "$text.primary" else "$text.secondary"
			end,
			on_hover = function(inside: boolean)
				hovered:set(inside)
			end,
			on_click = function()
				M.choose(key, id)
			end,
			on_aux_click = function(e: any)
				if e.button == "middle" then
					M.close_tab(key, id)
				end
			end,
			-- Dragged: along the strip, onto another window's (or the main window's)
			-- to go there, or out past every window, a window of its own under the
			-- pointer. A window's only tab moves its window instead, and merges where
			-- it's dropped on a strip.
			on_drag = function(): any
				return { window_tab = id, from = key, session = id }
			end,
			drag_preview = function(): Node
				return ui.row {
					h = TAB_H,
					max_w = TAB_MAX,
					pl = ui.raw(10, "as the tab's own"),
					pr = ui.raw(10, "as the tab's own"),
					items = "center",
					rounded = "$radius.lg",
					bg = "$zeron.selected.flat.bg",
					shadow = "$shadow.md",
					color = "$text.primary",
					ds.FadeText { title_of(id), min_w = 0, text_size = "$font.size.sm", weight = "$font.weight.medium" },
				}
			end,
			drag_moves_window = function(): boolean
				return not many()
			end,
			on_drag_outside = function(_payload: any, e: any)
				if not many() then
					return
				end
				local x, y = M.tab_origin()
				M.open({ id }, id, { under_pointer = { (e.grab_x or 0) + x, (e.grab_y or 0) + y } })
			end,
			drop_when = droppable,
			on_drop = function(payload: any)
				dropped(payload, key, id)
			end,
			ds.FadeText {
				function(): string
					return title_of(id)
				end,
				min_w = 0,
				grow = 1,
				text_size = "$font.size.sm",
				weight = "$font.weight.medium",
			},
			ui.row {
				w = 20,
				h = 20,
				shrink = 0,
				items = "center",
				justify = "center",
				ui.presence(function(): string
					if hovered:get() or chosen() then
						return "close"
					end
					local c = chat_of(id)
					return if c and c.status and SessionRow.URGENCY[c.status] then c.status else ""
				end, function(which: string): Node
					if which == "" then
						return ui.div {}
					end
					if which ~= "close" then
						return ui.div { id = `window-tab-{id}-state`, SessionRow.state(which :: any) }
					end
					return ds.IconButton {
						label = ui.t("shell.windows.close_tab"),
						tooltip = false,
						size = "sm",
						tone = "quiet",
						w = 20,
						h = 20,
						rounded = "$radius.sm",
						on_click = function()
							M.close_tab(key, id)
						end,
						ds.Icon { name = "close", size = 12 },
					}
				end, { shrink = 0 }),
			},
		},
	}
end)

local function window_tabs(key: string): Node
	local tabs = ui.computed(function(): { string }
		local w = find(M.list:get(), key)
		return if w then w.tabs else {}
	end)
	return ui.row {
		id = `window-tabs-{key}`,
		role = "tablist",
		drop_when = droppable,
		on_drop = function(payload: any)
			dropped(payload, key, nil)
		end,
		label = "Open chats",
		h = TITLE_H,
		shrink = 0,
		w_full = true,
		items = "center",
		gap = "$zeron.space.hair",
		window_drag = true,
		pl = function(): any
			local left = room(key)
			return ui.raw(left, "clear of the window's buttons at the left")
		end,
		pr = function(): any
			local _, right = room(key)
			return ui.raw(right, "clear of the window's buttons at the right")
		end,
		ui.each(tabs, function(id: string): Node
			return WindowTab { key = key, chat = id }
		end, { key = function(id: string): string
			return id
		end, direction = "row", gap = "$zeron.space.hair" }),
	}
end

local function body(key: string): Node
	return ui.presence(function(): string
		local w = find(M.list:get(), key)
		return if w and w.active then w.active else ""
	end, function(chat: string): Node
		if chat == "" then
			return ui.div {}
		end
		return ui.column {
			id = `window-chat-{chat}`,
			grow = 1,
			w_full = true,
			min_h = 0,
			LaneTab.Tab {
				tab = { id = slot_of(chat), kind = "side_chat", chat = chat, title = "", data = { window = true } },
			},
		}
	end, { grow = 1, w_full = true, min_h = 0 })
end

ui.windows(M.list, function(item: any, win: any)
	local key = item.id
	wins[key] = win
	return {
		title = title_of(item.active or item.tabs[1] or ""),
		width = 900,
		height = 720,
		min_width = 420,
		min_height = 320,
		under_pointer = item.under_pointer,
		frame_autosave = `chat-window:{key}`,
		ui.column {
			id = `window-{key}`,
			w_full = true,
			h_full = true,
			bg = "$zeron.inset.bg",
			on_key = function(e: any): boolean
				-- (⌘W, ⌃Tab here: the main window's keys are its own.)
				local cmd = if locale.platform() == "macos" then e.cmd else e.ctrl
				if cmd and not e.shift and (e.key == "w" or e.key == "W") then
					local w = find(M.list:peek(), key)
					if w and w.active then
						M.close_tab(key, w.active)
					end
					return true
				end
				if e.ctrl and e.key == "Tab" then
					local w = find(M.list:peek(), key)
					if w and #w.tabs > 1 then
						local at = table.find(w.tabs, w.active or "") or 1
						M.choose(key, w.tabs[(at - 1 + (if e.shift then -1 else 1)) % #w.tabs + 1])
					end
					return true
				end
				return false
			end,
			window_tabs(key),
			body(key),
		},
	}
end, {
	key = function(item: any): string
		return item.id
	end,
	on_close = closed,
})

-- Each window's title, its chosen tab's chat's (src/chat_windows.rs sets it).
ui.effect(function()
	for _, w in M.list:get() do
		local title = title_of(w.active or w.tabs[1] or "")
		local told = ui.shared(`window.{w.id}.title`, "")
		if told:peek() ~= title then
			told:set(title)
		end
	end
end)

-- What opened under the pointer opens, next launch, where it was left.
ui.effect(function()
	local list = M.list:get()
	local placed = false
	for _, w in list do
		if w.under_pointer then
			placed = true
		end
	end
	if placed then
		ui.after(1000, function()
			local now = M.list:peek()
			local out: { Item } = {}
			local changed = false
			for _, w in now do
				if w.under_pointer then
					local copy = table.clone(w)
					copy.under_pointer = nil
					table.insert(out, copy)
					changed = true
				else
					table.insert(out, w)
				end
			end
			if changed then
				M.list:set(out)
			end
		end)
	end
end)

return M
