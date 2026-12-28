--!strict
-- AeroSpace-style letter (A-Z except H/J/K/L) and numbered (1-9) workspace bindings for OmniWM.
-- Uses native omniwm.cmd actions so bindings fire directly without callback context issues.
local workspaces: { { key: string, target: number } } = {
    { key = "B", target = 1 },  -- Chrome
    { key = "C", target = 2 },  -- Claude, Antigravity, Gemini
    { key = "D", target = 3 },  -- Discord
    { key = "M", target = 4 },  -- Messages
    { key = "O", target = 5 },  -- OBS
    { key = "S", target = 6 },  -- Steam
    { key = "T", target = 7 },  -- Rex
    { key = "Z", target = 8 },  -- Zoom
    { key = "A", target = 9 },
    { key = "E", target = 10 },
    { key = "F", target = 11 },
    { key = "G", target = 12 },
    { key = "I", target = 13 },
    { key = "N", target = 14 },
    { key = "P", target = 15 },
    { key = "Q", target = 16 },
    { key = "R", target = 17 },
    { key = "U", target = 18 },
    { key = "V", target = 19 },
    { key = "W", target = 20 },
    { key = "X", target = 21 },
    { key = "Y", target = 22 },
    { key = "1", target = 23 },
    { key = "2", target = 24 },
    { key = "3", target = 25 },
    { key = "4", target = 26 },
    { key = "5", target = 27 },
    { key = "6", target = 28 },
    { key = "7", target = 29 },
    { key = "8", target = 30 },
    { key = "9", target = 31 },
}

for _, ws in workspaces do
    omniwm.keymap.set("Option+" .. ws.key, omniwm.cmd.switchWorkspace(ws.target), {
        label = "Switch to workspace " .. ws.key,
    })

    omniwm.keymap.set("Option+Shift+" .. ws.key, omniwm.cmd.moveToWorkspace(ws.target), {
        label = "Move window to workspace " .. ws.key,
    })
end

-- Toggle focused column between 98% width (leaves room for neighbor peeking under the Dock) and 50%.
omniwm.keymap.set("Option+Return", function(ctx)
    local isWide = false
    if ctx.windowId and ctx.windows and ctx.monitors then
        local win = nil
        for _, w in ctx.windows do
            if w.id == ctx.windowId then
                win = w
                break
            end
        end
        if win and win.frame then
            for _, m in ctx.monitors do
                if m.id == win.monitor and m.visibleFrame then
                    isWide = win.frame.width >= m.visibleFrame.width * 0.92
                    break
                end
            end
        end
    end

    local target = if isWide then "50%" else "98%"
    if ctx.windowId then
        omniwm.dispatch("window", "set-container-primary-span", ctx.windowId, target)
    else
        omniwm.dispatch(omniwm.cmd.setContainerPrimarySpan(target))
    end
end, {
    label = "Toggle column width 98% / 50%",
    reads = { "windows", "monitors", "frames" },
})

omniwm.log("Loaded " .. tostring(#workspaces) .. " workspace bindings (letters + 1-9) + Option+Return 98%/50% toggle")
