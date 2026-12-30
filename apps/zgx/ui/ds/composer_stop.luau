local Button = require("@self/button")
local FadeText = require("@self/fade_text")
local Icon = require("@self/icon")
local IconButton = require("@self/icon_button").IconButton
local Kbd = require("@self/kbd")
local Menu = require("@self/menu")
local dock = require("@self/composer_dock")
local locale = require("@self/locale")
local material = require("@self/material")

local M = {}

export type Strip = { kind: "running" | "stopped", count: number }
export type Stops = {
	everything: (() -> boolean)?,
	keys: (() -> boolean)?,
	side_chats: (() -> number)?,
	strip: (() -> Strip?)?,
	unsent: State<{ dock.Queued }>?,
	on_everything: (() -> ())?,
	on_resume: (() -> ())?,
}
export type Sends = {
	on_send: ((id: string) -> ())?,
	on_edit: ((id: string) -> ())?,
	on_remove: ((id: string) -> ())?,
}

M.H = 32
M.GAP = 8
local SQUARE_W, ARROW_W = 34, 25
local FACE_W = SQUARE_W + 1 + ARROW_W
local MENU_W = 330
local INSET = 8.5
local OVER = "out to the composer's edge, which the menu opens over"
local ROW_H, ACTION_H = 32, 24

local function square(size: number, radius: number, ink: string): Node
	return ui.div { w = size, h = size, shrink = 0, rounded = ui.raw(radius, "the stop glyph's corner"), bg = ink }
end

function M.offers(stops: Stops?): boolean
	return stops ~= nil and stops.everything ~= nil and stops.everything() == true
end

local function choice(title: string, detail: () -> string, keys: string, shown: () -> boolean, run: () -> (), i: number, lit: State<number>, els: { any }): Node
	return ui.menu_item(Menu.lights(Menu.look({
		label = locale.t(title),
		on_click = run,
		items = "center",
		ui.div { w = "$zeron.menu.glyph.box", shrink = 0, items = "center", justify = "center", square(9, 2.5, "$text.tertiary") },
		ui.column {
			grow = 1,
			min_w = 0,
			FadeText { locale.t(title), text_size = "$font.size.md", line_height = "$font.line.md", weight = "$font.weight.medium", color = "$text.primary" },
			ui.text { detail, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.secondary", wrap = true },
		},
		ui.show(shown, Kbd { text = locale.s(keys), look = "plain", size = "md", tone = "quiet" }),
	}, true), i, lit, els))
end

function M.Button(props: { stops: Stops, on_stop: (() -> ())?, shift: number? }): Node
	local stops = props.stops
	local open = ui.use_state(false)
	local lit = ui.use_state(0)
	local els: { any } = {}
	local ring: Styles = { outline = "$zeron.focus.width", outline_color = "$zeron.focus.ring", outline_offset = -2 }
	local function count(): number
		return if stops.side_chats then stops.side_chats() else 0
	end
	local function keys(): boolean
		return stops.keys == nil or stops.keys() == true
	end
	local function stop()
		open:set(false)
		if props.on_stop then
			props.on_stop()
		end
	end
	local over = INSET + (props.shift or 0)
	local face = ui.row {
		shrink = 0,
		w = FACE_W,
		h = M.H,
		items = "center",
		rounded = "$radius.full",
		overflow = "hidden",
		Button {
			size = "md",
			icon = true,
			w = SQUARE_W,
			shrink = 0,
			rounded = 0,
			focus = ring,
			label = locale.t("ds.composer.stop"),
			on_click = stop,
			square(10, 3, "$zeron.primary.text"),
		},
		ui.div {
			w = 1,
			h = M.H,
			shrink = 0,
			bg = "$zeron.primary.bg",
			ui.div { w = 1, h = M.H, bg = "$zeron.primary.text", opacity = 0.25 },
		},
		Button {
			size = "md",
			icon = true,
			w = ARROW_W,
			shrink = 0,
			rounded = 0,
			focus = ring,
			label = locale.t("ds.composer_stop.more"),
			expanded = function(): boolean
				return open:get()
			end,
			on_click = function()
				open:toggle()
			end,
			Icon { name = "alt-arrow-down", size = 14 },
		},
	}
	return ui.menu(Menu.panel {
		open = open,
		anchor = ui.div { shrink = 0, w = FACE_W + INSET, mr = ui.raw(-over, OVER), pr = ui.raw(INSET, OVER), mt = ui.raw(-INSET, OVER), pt = ui.raw(INSET, OVER), face },
		placement = { side = "top", align = "end", offset = M.GAP },
		w = MENU_W,
		label = locale.t("ds.composer_stop.more"),
		ui.column {
			w_full = true,
			p = "$space.1",
			gap = "$zeron.list.gap",
			choice("ds.composer_stop.this_chat", function(): string
				local n = count()
				return if n > 0 then locale.s("ds.composer_stop.keep_going", { n = n }) else locale.s("ds.composer_stop.still_sent")
			end, "ds.composer_stop.esc", keys, stop, 1, lit, els),
			choice("ds.composer_stop.everything", function(): string
				local n = count()
				return if n > 0 then locale.s("ds.composer_stop.with_side_chats", { n = n }) else locale.s("ds.composer_stop.kept_unsent")
			end, "ds.composer_stop.shift_esc", keys, function()
				if stops.on_everything then
					stops.on_everything()
				end
			end, 2, lit, els),
		},
	})
end

local function action(label: string | () -> string, tooltip: string?, run: () -> ()): Node
	return Button {
		size = "sm",
		tone = "secondary",
		h = ACTION_H,
		label = label,
		tooltip = tooltip,
		on_click = run,
		ui.text { label, text_size = "$font.size.sm" },
	}
end

local function unsent_row(q: dock.Queued, row: State<dock.Queued>, sends: Sends): Node
	local hovered = ui.use_state(false)
	local function words(): string
		local said = string.gsub(row:get().text or "", "%s+", " ")
		return if string.find(said, "%S") then said else locale.s("ds.composer_stop.only_files")
	end
	local function quiet(icon: Icon.Name, key: string, run: ((id: string) -> ())?): Node?
		if not run then
			return nil
		end
		return IconButton {
			icon = icon,
			label = locale.t(key),
			tooltip = locale.s(key),
			size = "sm",
			tone = "quiet",
			on_focus = function()
				hovered:set(true)
			end,
			on_blur = function()
				hovered:set(false)
			end,
			on_click = function()
				run(q.id)
			end,
		}
	end
	return ui.row {
		w_full = true,
		h = ROW_H,
		shrink = 0,
		gap = "$zeron.space.snug",
		items = "center",
		role = "listitem",
		label = words,
		on_hover = function(inside: boolean)
			hovered:set(inside)
		end,
		ui.div { w = 11, shrink = 0 },
		FadeText { words, grow = 1, text_size = "$font.size.md", color = "$text.primary" },
		ui.row {
			gap = "$zeron.space.hair",
			items = "center",
			shrink = 0,
			opacity = ui.tween(ui.computed(function(): number
				return if hovered:get() then 1 else 0
			end), { duration = 120 }),
			quiet("pen", "ds.composer_dock.edit", sends.on_edit),
			quiet("trash-bin-minimalistic", "ds.composer_dock.remove", sends.on_remove),
		},
		action(locale.s("ds.composer_stop.send"), nil, function()
			if sends.on_send then
				sends.on_send(q.id)
			end
		end),
	}
end

function M.Strip(stops: Stops, sends: Sends): Node
	local function strip(): Strip?
		return if stops.strip then stops.strip() else nil
	end
	local unsent = ui.computed(function(): { dock.Queued }
		return if stops.unsent then stops.unsent:get() else {}
	end)
	local function running(): boolean
		local s = strip()
		return s ~= nil and s.kind == "running"
	end
	local function said(): string
		local s = strip()
		if not s then
			return ""
		elseif s.kind == "running" then
			return locale.s("ds.composer_stop.running", { n = s.count })
		end
		return if s.count > 0 then locale.s("ds.composer_stop.stopped", { n = s.count }) else locale.s("ds.composer_stop.stopped_alone")
	end
	local function resume_words(): string
		local s = strip()
		return locale.s(if s and s.count > 0 then "ds.composer_stop.resume_all" else "ds.composer_stop.resume")
	end
	local lead = ui.row {
		w_full = true,
		h = ROW_H,
		shrink = 0,
		gap = "$zeron.space.snug",
		items = "center",
		role = "status",
		ui.div {
			w = 11,
			h = 11,
			shrink = 0,
			items = "center",
			justify = "center",
			ui.show(running, ui.div { w = 11, h = 11, rounded = "$radius.full", border = 1.5, border_style = "dashed", border_color = "$text.secondary" }, square(9, 2.5, "$text.tertiary")),
		},
		FadeText { said, grow = 1, text_size = "$font.size.md", color = "$text.primary" },
		ui.show(function(): boolean
			return M.offers(stops)
		end, ui.show(running, action(locale.s("ds.composer_stop.stop_all"), locale.s("ds.composer_stop.stop_all_hint"), function()
			if stops.on_everything then
				stops.on_everything()
			end
		end), action(resume_words, locale.s("ds.composer_stop.resume_hint"), function()
			if stops.on_resume then
				stops.on_resume()
			end
		end))),
	}
	return ui.show(function(): boolean
		return strip() ~= nil or #unsent:get() > 0
	end, ui.div {
		w_full = true,
		pb = "$space.2",
		ui.column {
			id = "composer-stopped",
			class = "composer-stopped",
			w_full = true,
			pl = "$space.3",
			pr = "$zeron.space.tight",
			py = "$space.1",
			rounded = ui.raw(14, "the strip's corner, between its buttons' and the composer's"),
			border = 1,
			border_color = "$zeron.composer.edge",
			bg = function(): string
				return if material.see_through() then "$surface.base" else "$zeron.composer.solid"
			end,
			backdrop_blur = function(): number
				return if material.see_through() then 16 else 0
			end,
			ui.show(function(): boolean
				return strip() ~= nil
			end, lead),
			ui.show(function(): boolean
				return #unsent:get() > 0
			end, ui.column {
				w_full = true,
				role = "list",
				label = locale.t("ds.composer_stop.unsent"),
				ui.each(unsent, function(q: dock.Queued, _i: number, row: State<dock.Queued>): Node
					return unsent_row(q, row, sends)
				end, {
					key = function(q: dock.Queued): string
						return q.id
					end,
					w_full = true,
				}),
			}),
		},
	})
end

return M
