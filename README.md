# nix-config

Deshun's macOS configuration managed with nix-darwin and Home Manager.

## Apply Changes

```bash
# Update flake inputs, rebuild, then commit & push to master
nup

# Rebuild without updating flake inputs
sudo HOSTNAME="$(scutil --get LocalHostName)" /run/current-system/sw/bin/darwin-rebuild switch --flake "path:$HOME/nix-config" --impure
```

## Layout

- `flake.nix` / `flake.lock` - Flake entry point and pinned inputs
- `modules/system.nix` - macOS defaults, system packages, Homebrew brews/casks, sudoers, and launchd daemons
- `modules/home-manager.nix` - Home Manager packages, Hermes helper/tailscale agents, daily flake update, and `nup`
- `modules/programs/` - Per-app configs (AeroSpace, OmniWM, Rex, Karabiner, HRM, Zsh, Git, GitHub CLI, Neovim, dev tooling)
- `omniwm/` - OmniWM Luau settings, keybindings, and shell layout
- `rex/` - Rex Lua configuration and helper script
- `nvim/` - LazyVim configuration

## Notes

- All changes go directly on `master` and are pushed to `origin/master` after a successful rebuild.
- `.claude/settings.json` is symlinked from `~/.claude/settings.json` (mutable symlink).
- `.claude/settings.local.json`, `raycast/`, and `gh/hosts.yml` are gitignored for local/private state.
