# Repository Guidelines

- **Branch & push workflow**: Always work directly on `master` (do not create feature branches). Whenever a `darwin-rebuild` build succeeds, commit all changes directly to `master` and push to `origin/master`.
- **Rebuild command (passwordless via sudoers)**:
  ```bash
  sudo -n HOSTNAME=Deshuns-Personal-MacBook-Pro /run/current-system/sw/bin/darwin-rebuild switch --flake path:/Users/deshunc/nix-config --impure
  ```
  Use the literal `HOSTNAME` value (avoid `$(scutil --get LocalHostName)`) and run `darwin-rebuild switch`, `git add`, `git commit`, and `git push` as **separate** commands (avoid `&&`, `|`, or `$(...)`) so scoped permission allow-rules prefix-match cleanly.
  `modules/system.nix` grants `NOPASSWD: SETENV:` for `/run/current-system/sw/bin/darwin-rebuild` and `/usr/sbin/installer`.
- **Update + rebuild + commit + push**: `nup` runs `nix flake update`, rebuilds, and automatically commits and pushes to `master` on success.
- **Keep live Hermes state intact**: `~/.hermes/local/home-manager.nix` symlinks directly to `modules/home-manager.nix`. Do not break `installHermesHelper`, `hermes-helper`, `hermes-tailscale`, or `imsg`.
- **Note on gitignored local files**: `.claude/settings.local.json`, `raycast/`, and `gh/hosts.yml` are excluded from git.
