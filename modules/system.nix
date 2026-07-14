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
  ];

  system.defaults = {
    controlcenter.Bluetooth = true;
    dock = {
      autohide = false;
      show-recents = false;
      orientation = "left";
      wvous-br-corner = 1;
      persistent-apps = [
        "/Applications/Arc.app"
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
      "company.thebrowser.Browser" = {
        # Arc is Chromium-based. This disables Arc's built-in password manager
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
    ${user} ALL=(root) NOPASSWD: /run/current-system/sw/bin/darwin-rebuild
  '';

  system.activationScripts.preActivation.text = ''
    if [ -d /Users/${user}/nix-config/.git ]; then
      chown -R ${user}:staff /Users/${user}/nix-config/.git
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
      "manaflow-ai/cmux/cmux"
      "1password"
      "claude"
      "docker"
      "arc"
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
