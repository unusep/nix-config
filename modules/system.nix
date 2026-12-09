{
  pkgs,
  user,
  self,
  ...
}:
{
  system.primaryUser = user;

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
    vscode
    defaultbrowser
    keepingyouawake
  ];

  # KeepingYouAwake: start at login and keep the Mac awake indefinitely.
  launchd.user.agents.keepingyouawake.serviceConfig = {
    ProgramArguments = [ "/usr/bin/open" "-a" "/Applications/Nix Apps/KeepingYouAwake.app" ];
    RunAtLoad = true;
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
        "/Applications/cmux.app"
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
    ${user} ALL=(root) NOPASSWD: /run/current-system/sw/bin/darwin-rebuild, /usr/sbin/installer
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
      cleanup = "uninstall";
      upgrade = true;
    };
    taps = [
      "manaflow-ai/cmux"
      "wontaeyang/hrm"
    ];
    brews = [
      "direnv"
      # Homebrew provides a bottle; the nixpkgs watchman package builds a
      # large Facebook C++ stack from source on Darwin.
      "watchman"
      "watchexec"
    ];
    casks = [
      "openscad"
      "bambu-studio"
      "surfshark"
      "manaflow-ai/cmux/cmux"
      "1password"
      "claude"
      "docker"
      "google-chrome"
      "wontaeyang/hrm/hrm"
      "karabiner-elements"
      "ollama"
      "raycast"
      "zoom"
      "obs"
      "steam"
      "epic-games"
      "discord"
      "slack"
    ];
  };

  system.configurationRevision = self.rev or self.dirtyRev or null;
  system.stateVersion = 5;
}
