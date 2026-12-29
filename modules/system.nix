{
  config,
  pkgs,
  user,
  self,
  ...
}:
{
  system.primaryUser = user;

  # Stop nix-darwin from installing /run/current-system/sw/bin/zsh so macOS's
  # /bin/zsh is the only zsh on PATH (avoids macOS sandbox-exec failures).
  # Keep /etc/zshenv so Nix paths and environment variables still load for zsh.
  programs.zsh.enable = false;
  environment.etc."zshenv".text = ''
    if [ -n "''${__ETC_ZSHENV_SOURCED-}" ]; then return; fi
    __ETC_ZSHENV_SOURCED=1

    if [[ -o rcs && -o global_rcs ]]; then
      if [ -z "''${__NIX_DARWIN_SET_ENVIRONMENT_DONE-}" ]; then
        . ${config.system.build.setEnvironment}
      fi

      for p in ''${(z)NIX_PROFILES}; do
        fpath=($p/share/zsh/site-functions $p/share/zsh/$ZSH_VERSION/functions $p/share/zsh/vendor-completions $fpath)
      done
    fi

    if test -f /etc/zshenv.local; then
      source /etc/zshenv.local
    fi
  '';

  nix.settings.experimental-features = "nix-command flakes";
  nix.enable = false; # required when using Determinate Nix installer
  nixpkgs.config.allowUnfree = true;

  users.users.${user} = {
    name = user;
    home = "/Users/${user}";
  };

  environment.systemPackages = with pkgs; [
    vim
    git
    curl
    aerospace
    defaultbrowser
    keepingyouawake
  ];

  # KeepingYouAwake: start at login and keep the Mac awake indefinitely.
  launchd.user.agents.keepingyouawake.serviceConfig = {
    ProgramArguments = [
      "/usr/bin/open"
      "-a"
      "/Applications/Nix Apps/KeepingYouAwake.app"
    ];
    RunAtLoad = true;
  };

  # While KeepingYouAwake is on (it runs a child `caffeinate`), also block
  # lid-close sleep via `pmset disablesleep 1`; restore it when it's off.
  launchd.daemons.kya-lid-sleep = {
    script = ''
      want=0
      if kya=$(/usr/bin/pgrep -x KeepingYouAwake) && /usr/bin/pgrep -P "$kya" -x caffeinate >/dev/null; then
        want=1
      fi
      have=$(/usr/bin/pmset -g | /usr/bin/awk '/SleepDisabled/ {print $2}')
      [ "$want" = "''${have:-0}" ] || /usr/bin/pmset -a disablesleep "$want"
    '';
    serviceConfig = {
      StartInterval = 5;
      RunAtLoad = true;
    };
  };

  system.defaults = {
    CustomUserPreferences."info.marcel-dierkes.KeepingYouAwake" = {
      "info.marcel-dierkes.KeepingYouAwake.ActivateOnLaunch" = true;
      "info.marcel-dierkes.KeepingYouAwake.TimeInterval" = 0; # 0 = indefinitely
      "info.marcel-dierkes.KeepingYouAwake.BatteryCapacityThresholdEnabled" = false;
      "info.marcel-dierkes.KeepingYouAwake.LowPowerModeMonitoringEnabled" = false;
    };
    controlcenter.Bluetooth = true;
    dock = {
      autohide = false;
      show-recents = false;
      orientation = "left";
      wvous-br-corner = 1;
      persistent-apps = [
        "/Applications/Google Chrome.app"
        "/Applications/Rex.app"
        "/System/Applications/Messages.app"
      ];
    };
    finder = {
      AppleShowAllExtensions = true;
      _FXShowPosixPathInTitle = true;
    };
    NSGlobalDomain = {
      AppleInterfaceStyle = "Dark";
      KeyRepeat = 2;
      "com.apple.trackpad.scaling" = 3.0;
    };
    CustomUserPreferences = {
      "com.superlogical.rex" = {
        SUAutomaticallyUpdate = true;
        SUEnableAutomaticChecks = true;
        SUScheduledCheckInterval = 86400.0;
        "Workspace.activityGrouping" = "priority";
        "Workspace.darkThemeID" = "merino-dark";
        "Workspace.hiddenChromeButtons" = [
          "commandPalette"
          "newTab"
        ];
        "Workspace.interfaceStyle" = "blendTheme";
        "Workspace.lightThemeID" = "merino-light";
        "Workspace.sidebarPosition" = "left";
        "Workspace.tabIconTintMode" = "off";
        "Workspace.tabStyle" = "vertical";
        "Workspace.hiddenPaneButtons" = [ "close" "float" "minimize" "splitDown" "splitRight" "zoom" ];
        "Workspace.paneDensity" = "comfortable";
        "Workspace.paneHeaderVisibility" = "always";
        "Workspace.shellIconTheme" = "default";
        "Workspace.showsActivePaneBorder" = true;
        "Workspace.showsPaneHeaders" = true;
        "Workspace.tabsFillAvailableSpace" = false;
        "Workspace.toolbarBehavior" = "alwaysShow";
        "rex.agents.names-sessions" = false;
        "rex.server.automatic-restart-enabled" = true;
        "rex.server.block-plugin-reload-enabled" = false;
        "rex.server.run-mode" = "bundled";
      };
      "com.google.Chrome" = {
        # Disables Chrome's built-in password manager
        # and force-installs the 1Password browser extension.
        PasswordManagerEnabled = false;
        ExtensionInstallForcelist = [
          "aeblfdkhhhdcdjpifhhbdiojplfjncoa;https://clients2.google.com/service/update2/crx"
        ];
      };
    };
  };

  security.pam.services.sudo_local.touchIdAuth = true;

  environment.etc."sudoers.d/darwin-rebuild".text = ''
    ${user} ALL=(root) NOPASSWD: SETENV: /run/current-system/sw/bin/darwin-rebuild, /usr/sbin/installer
  '';

  # Global Hermes Agent managed baseline (root-owned, enforced across all profiles).
  environment.etc."hermes/config.yaml".text = ''
    terminal:
      backend: glassbox
    approvals:
      cron_mode: deny
      unattended_mode: deny
      single_query_mode: deny
      deny:
        - "git push --force*"
        - "*| *sh"
        - "*| *bash"
        - "sudo *"
        - "security find-*-password*"
        - "security dump-keychain*"
    security:
      redact_secrets: true
    checkpoints:
      enabled: true
    plugins:
      auto_apply: false
      entries:
        glassbox:
          settings:
            network: true
            audit: true
            deny_paths:
              - "~/.local/share/muse-glimmer/local.key"
              - "~/Library/Group Containers/2BUA8C4S2C.com.1password"
              - "~/Library/Group Containers/group.2BUA8C4S2C.com.1password"
              - "~/Library/Application Support/1Password"
  '';

  system.activationScripts.preActivation.text = ''
    if [ -d /Users/${user}/nix-config/.git ]; then
      chown -R ${user}:staff /Users/${user}/nix-config/.git
    fi
  '';

  system.activationScripts.postActivation.text = ''
    # Prevent macOS DarkWake/Bluetooth loop on battery by disabling TCPKeepAlive and PowerNap
    echo "Configuring power management (disabling tcpkeepalive and powernap on battery)..."
    /usr/bin/pmset -b tcpkeepalive 0
    /usr/bin/pmset -b powernap 0

    # Ensure Google Chrome is the default browser
    if ! sudo -u ${user} ${pkgs.defaultbrowser}/bin/defaultbrowser | grep -q '^\* chrome$'; then
      sudo -u ${user} ${pkgs.defaultbrowser}/bin/defaultbrowser chrome
    fi
  '';

  homebrew = {
    enable = true;
    onActivation = {
      autoUpdate = true;
      cleanup = "uninstall";
      # Keep cask upgrades off so sudo-requiring casks never block unattended
      # rebuilds; CLI formulae are upgraded by `nup`.
      upgrade = false;
    };
    taps = [
      "wontaeyang/hrm"
      "artemnovichkov/tap"
      "thaw-app/tap"
    ];
    brews = [
      # Homebrew provides a bottle; the nixpkgs watchman package builds a
      # large Facebook C++ stack from source on Darwin.
      "watchman"
      "watchexec"
      "artemnovichkov/tap/hinge"
    ];
    casks = [
      "rex-app"
      "codex"
      "bambu-studio"
      "1password"
      "claude"
      "google-chrome"
      "wontaeyang/hrm/hrm"
      "karabiner-elements"
      "omniwm"
      "thaw-app/tap/thaw@2"
      "ollama-app"
      "raycast"
      "zoom"
      "obs"
      "steam"
      "epic-games"
      "discord"
      "slack"
      "chatgpt"
      "google-gemini"
      "pi-roam"
    ];
  };

  system.configurationRevision = self.rev or self.dirtyRev or null;
  system.stateVersion = 5;
}
