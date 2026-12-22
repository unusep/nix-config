{ config, lib, ... }:
let
  rexCli = "/opt/homebrew/bin/rex";
  socket = "${config.home.homeDirectory}/Library/Application Support/rex/server.sock";
  server = "unix://${lib.replaceStrings [ " " ] [ "%20" ] socket}";
in
{
  xdg.configFile."rex/init.lua".source = ../../rex/init.lua;

  home.activation.reloadRex = lib.hm.dag.entryAfter [ "linkGeneration" ] ''
    if [[ -x "${rexCli}" && -S "${socket}" ]]; then
      if ! run "${rexCli}" --autostart=false --server "${server}" config reload; then
        echo "Rex config was installed, but the running server did not reload it." >&2
      fi
    fi
  '';

  launchd.agents.rex-mirror-single-pane-title = {
    enable = true;
    config = {
      Label = "org.nix.rex-mirror-single-pane-title";
      KeepAlive.PathState."${socket}" = true;
      ProgramArguments = [
        rexCli
        "--autostart=false"
        "--server"
        server
        "do"
        "${../../rex/mirror-single-pane-title.lua}"
        "--all"
      ];
    };
  };
}
