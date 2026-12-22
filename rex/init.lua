-- Zellij Unlock-First, using Rex client actions.
-- Upstream preset: zellij-utils/assets/keybinds/unlock-first.kdl (8eb44188).
local exit_all = "client.mode.exit_all"
local enter_mode = "client.mode.enter"
local modes = {
    { key = "p", name = "pane", title = "Pane" },
    { key = "t", name = "tab", title = "Tab" },
    { key = "r", name = "resize", title = "Resize" },
    { key = "s", name = "scroll", title = "Scroll" },
    { key = "o", name = "session", title = "Session" },
}
local directions = {
    { key = "h", name = "left", opposite = "right" },
    { key = "j", name = "down", opposite = "up" },
    { key = "k", name = "up", opposite = "down" },
    { key = "l", name = "right", opposite = "left" },
}

local function move_session(ctx, step)
    local result, err = rex.call("session.list", {})
    assert(result, err)
    local sessions = result.sessions
    for index, session in ipairs(sessions) do
        if session.session_id == ctx.session_id then
            local destination = index + step
            if destination < 1 or destination > #sessions then return end
            local before = sessions[step < 0 and destination or destination + 1]
            local moved, move_err = rex.call("session.move", {
                session_id = ctx.session_id,
                before_session_id = before and before.session_id or nil,
            })
            assert(moved, move_err)
            rex.client.queue("session.refresh")
            return
        end
    end
end

local function view_session()
    local view, err = rex.session.view{}
    return assert(view, err)
end

local function tab_anchor(window)
    local tiled = window.layers[1]
    local first = tiled and tiled.blocks[1]
    return first and first.block_id or window.focused_block_id
end

local function move_pane_to_tab()
    local view = view_session()
    local source_pane
    local anchors = {}
    local items = { { id = "new-tab", title = "New tab" } }
    for index, window in ipairs(view.windows) do
        if window.window_id == view.active_window_id then
            source_pane = window.focused_block_id
        else
            local anchor = tab_anchor(window)
            if anchor then
                local id = tostring(index)
                anchors[id] = anchor
                table.insert(items, { id = id, title = "Tab " .. index .. "  ·  " .. window.label })
            end
        end
    end
    if not source_pane then return end
    local destination = rex.ui.pick{ title = "Move pane to tab", items = items }
    if not destination then return end
    if destination == "new-tab" then
        rex.client.queue(exit_all)
        rex.client.queue("pane.move_to_new_tab")
        return
    end
    local moved, err = rex.call("session.move_block", {
        session_id = view.session_id,
        block_id = source_pane,
        anchor_block_id = assert(anchors[destination], "No pane in the selected tab"),
    })
    assert(moved, err)
    rex.client.queue(exit_all)
end

local function move_tab_to_session()
    local view = view_session()
    if not view.active_window_id then return end
    local result, err = rex.call("session.list", {})
    assert(result, err)
    local items = {}
    for _, session in ipairs(result.sessions) do
        if session.session_id ~= view.session_id then
            table.insert(items, { id = session.session_id, title = session.label })
        end
    end
    if #items == 0 then return end
    local destination = rex.ui.pick{ title = "Move tab to session", items = items }
    if not destination then return end
    local moved, move_err = rex.call("session.transfer_window", {
        session_id = view.session_id,
        window_id = view.active_window_id,
        to_session_id = destination,
        focus = true,
    })
    assert(moved, move_err)
    rex.client.queue(exit_all)
    rex.client.queue("session.refresh")
    rex.client.queue("session.select", { session_id = destination, window_id = view.active_window_id })
end

local function move_tab(step)
    local view = view_session()
    for index, window in ipairs(view.windows) do
        if window.window_id == view.active_window_id then
            local destination = index + step
            if destination < 1 then
                rex.client.queue("client.tab.move_to_previous_session")
            elseif destination > #view.windows then
                rex.client.queue("client.tab.move_to_next_session")
            else
                rex.client.queue("client.tab.move", { direction = step < 0 and "backward" or "forward" })
            end
            return
        end
    end
end

local bindings = {
    unlocked = {},
    pane = {
        { "tab", "Cycle pane focus", "pane.focus_next" },
        { "n", "New pane", "pane.split.auto", lock = true },
        { "m", "Move pane", enter_mode, { name = "move-pane" } },
        { "a", "New floating pane", "pane.new_floating", lock = true },
        { "d", "Split down", "pane.split.down", lock = true },
        { "r", "Split right", "pane.split.right", lock = true },
        { "x", "Close pane", "pane.close", lock = true },
        { "f", "Zoom pane", "pane.zoom", lock = true },
        { "e", "Toggle floating pane", "pane.float", lock = true },
        { "c", "Rename pane", "pane.rename", lock = true },
    },
    tab = {
        { "k", "Previous tab", "client.tab.previous" },
        { "j", "Next tab", "client.tab.next" },
        { "n", "New tab", "client.tab.new", lock = true },
        { "m", "Move tab", enter_mode, { name = "move-tab" } },
        { "x", "Close tab", "client.tab.close", lock = true },
        { "r", "Rename tab", "client.tab.rename", lock = true },
        { "u", "Mute tab", "client.tab.mute", lock = true },
    },
    resize = {},
    ["move-pane"] = {
        { "t", "Move pane to tab…", run = move_pane_to_tab },
    },
    ["move-tab"] = {
        { "k", "Move tab backward", run = function() move_tab(-1) end },
        { "j", "Move tab forward", run = function() move_tab(1) end },
        { "s", "Move tab to session…", run = move_tab_to_session },
    },
    ["move-session"] = {
        { "h", "Move session up", run = function(ctx) move_session(ctx, -1) end },
        { "l", "Move session down", run = function(ctx) move_session(ctx, 1) end },
    },
    scroll = {
        { "k", "Line up", "client.scroll.lines", { count = -1 }, repeats = true },
        { "j", "Line down", "client.scroll.lines", { count = 1 }, repeats = true },
        { "h", "Page up", "client.scroll.page_up", repeats = true },
        { "l", "Page down", "client.scroll.page_down", repeats = true },
        { "u", "Half page up", "client.scroll.pages", { count = -0.5 }, repeats = true },
        { "d", "Half page down", "client.scroll.pages", { count = 0.5 }, repeats = true },
        { "[", "Previous prompt", "client.prompt.previous" },
        { "]", "Next prompt", "client.prompt.next" },
        { "ctrl+c", "Jump to live output", "client.scroll.bottom", lock = true },
        { "f", "Find text", "client.find.open", lock = true },
        { "v", "Copy mode", "pane.copy_mode.enter", lock = true },
    },
    session = {
        { "n", "New session", "session.new", lock = true },
        { "x", "Close session", "session.close", lock = true },
        { "m", "Move session", enter_mode, { name = "move-session" } },
        { "w", "Session picker", "session.switch", lock = true },
        { "r", "Rename session", "session.rename", lock = true },
        { "h", "Previous session", "session.previous", lock = true },
        { "l", "Next session", "session.next", lock = true },
        { "c", "Rex settings", "client.settings", lock = true },
    },
}

for _, direction in ipairs(directions) do
    local key = direction.key
    table.insert(bindings.pane, { key, "Focus " .. direction.name, "pane.focus", { direction = direction.name, wrap = false } })
    table.insert(bindings["move-pane"], { key, "Move pane " .. direction.name, "pane.move", { direction = direction.name } })
    table.insert(bindings.resize, { key, "Grow toward " .. direction.name, "pane.resize", { direction = direction.name } })
    table.insert(bindings.resize, { "shift+" .. direction.key, "Shrink from " .. direction.name, "pane.resize", { direction = direction.opposite } })
end

-- These override pane navigation only while a Rex list has focus.
rex.bind("palette/ctrl+j", "client.list.next")
rex.bind("palette/ctrl+k", "client.list.previous")
rex.bind("switcher/ctrl+j", "client.list.next")
rex.bind("switcher/ctrl+k", "client.list.previous")

-- Navigation is available in the base keymap, without unlocking.
rex.bind("cmd+j", "client.tab.next")
rex.bind("cmd+k", "client.tab.previous")
rex.bind("cmd+h", "session.previous")
rex.bind("cmd+l", "session.next")
rex.bind("cmd+o", "session.switch")
rex.bind("cmd+b", "client.sidebar.toggle")
rex.bind("cmd+r", "client.tab.rename")
rex.bind("shift+cmd+r", "session.rename")

for _, direction in ipairs(directions) do
    rex.bind("ctrl+" .. direction.key, "pane.focus", { direction = direction.name, wrap = false })
end

-- Use the client's base keymap as Locked so ordinary input reaches the terminal.
rex.bind("ctrl+g", enter_mode, { name = "unlocked" })
rex.bind("alt+n", "pane.split.auto")
rex.bind("alt+i", "client.tab.move.backward")
rex.bind("alt+o", "client.tab.move.forward")
rex.bind("alt+j", "pane.focus.down")
rex.bind("alt+down", "pane.focus.down")
rex.bind("alt+k", "pane.focus.up")
rex.bind("alt+up", "pane.focus.up")

local function perform(row, ctx)
    if row.run then return row.run(ctx) end
    if row.lock then
        rex.client.queue(exit_all)
    end
    rex.client.queue(row[3], row[4])
end

local function register_mode(name, title, back_label)
    rex.mode(name, { exclusive = true })
    local rows = bindings[name]

    -- Keep the selector underneath each child so Escape returns to it.
    if name == "unlocked" then
        for _, mode in ipairs(modes) do
            table.insert(rows, { mode.key, mode.title .. " mode", enter_mode, { name = mode.name } })
        end
        table.insert(rows, { "esc", "Return to typing", "client.mode.exit" })
    else
        table.insert(rows, { "esc", back_label or "Back to modes", "client.mode.exit" })
    end
    table.insert(rows, { "ctrl+g", "Return to typing", exit_all })

    local items = {}
    for index, row in ipairs(rows) do
        local keys = type(row[1]) == "table" and row[1] or { row[1] }
        local action, args = row[3], row[4]
        if row.lock or row.run or name == "scroll" or row[1] == "esc" then
            action = "unlock_first_" .. name:gsub("-", "_") .. "_" .. index
            args = nil
            rex.action{
                name = action,
                title = row[2],
                repeats = row.repeats,
                run = function(ctx) return perform(row, ctx) end,
            }
        end
        for _, key in ipairs(keys) do
            rex.bind(name .. "/" .. key, action, args)
        end
        table.insert(items, { id = tostring(index), title = table.concat(keys, " / ") .. "  ·  " .. row[2] })
    end
    local help = "unlock_first_" .. name:gsub("-", "_") .. "_help"
    rex.action{
        name = help,
        title = title .. " shortcuts",
        run = function(ctx)
            local choice = rex.ui.pick{ title = title .. " shortcuts", items = items }
            if choice then return perform(rows[tonumber(choice)], ctx) end
        end,
    }
    rex.bind(name .. "/shift+/", help)
end

register_mode("unlocked", "Unlock-First")
for _, mode in ipairs(modes) do
    register_mode(mode.name, mode.title)
end

register_mode("move-pane", "Move Pane", "Back to Pane mode")
register_mode("move-tab", "Move Tab", "Back to Tab mode")
register_mode("move-session", "Move Session", "Back to Session mode")
