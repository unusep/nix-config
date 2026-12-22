rex.on("window_label_changed", function(_, event)
    local view = rex.session.view{}
    if not view then return end

    for _, tab in ipairs(view.windows) do
        if tab.window_id == event.window_id and tab.label == event.label then
            local pane
            for _, layer in ipairs(tab.layers) do
                for _, block in ipairs(layer.blocks) do
                    if pane then return end
                    pane = block
                end
            end

            if pane and pane.label ~= tab.label then
                local renamed, err = rex.session.set_block_label{
                    block_id = pane.block_id,
                    label = tab.label,
                }
                assert(renamed, err)
            end
            return
        end
    end
end)
