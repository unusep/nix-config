{
  pkgs,
  user,
  config,
  ...
}:
{
  home.homeDirectory = "/Users/${user}";
  home.stateVersion = "24.05";

  # One macOS permission identity for the official Hermes CLI and all profiles.
  home.activation.installHermesHelper =
    config.lib.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ]
      ''
        if [ -z "''${DRY_RUN_CMD:-}" ]; then
        (
        set -eu
        umask 077
        app="$HOME/Applications/Hermes Helper.app"
        mkdir -p "$HOME/Applications" "$HOME/.hermes/logs"
        work=$(/usr/bin/mktemp -d "$HOME/Applications/.hermes-build.XXXXXXXX")
        trap '/bin/rm -rf "$work"' EXIT
        bundle="$work/Hermes Helper.app"
        mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
        cat > "$work/main.swift" <<'SWIFT'
        import Foundation
        import Darwin
        import AppKit
        import Contacts
        import EventKit
        import Photos
        import AVFoundation
        import UserNotifications
        import CoreLocation
        import CoreBluetooth
        import Network
        import ApplicationServices

        // User-initiated setup only. This mode never starts the gateway.
        final class PermissionSetup: NSObject, CLLocationManagerDelegate, CBCentralManagerDelegate {
            let contacts = CNContactStore()
            let events = EKEventStore()
            let location = CLLocationManager()
            var bluetooth: CBCentralManager?
            var browser: NWBrowser?
            func centralManagerDidUpdateState(_ central: CBCentralManager) {}
            func begin(_ item: String) {
                let finish: () -> Void = { DispatchQueue.main.async { NSApp.terminate(nil) } }
                switch item {
                case "contacts":
                    contacts.requestAccess(for: .contacts) { _,_ in finish() }
                case "calendars":
                    events.requestFullAccessToEvents { _,_ in finish() }
                case "reminders":
                    events.requestFullAccessToReminders { _,_ in finish() }
                case "photos":
                    PHPhotoLibrary.requestAuthorization(for: .readWrite) { _ in finish() }
                case "camera","microphone":
                    AVCaptureDevice.requestAccess(for: item == "camera" ? .video : .audio) { _ in finish() }
                case "notifications":
                    UNUserNotificationCenter.current().requestAuthorization(options: [.alert,.sound,.badge]) { _,_ in finish() }
                case "accessibility":
                    _ = AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt":true] as CFDictionary)
                case "input":
                    _ = CGRequestListenEventAccess()
                case "screen":
                    _ = CGRequestScreenCaptureAccess()
                case "location":
                    location.delegate = self
                    location.requestWhenInUseAuthorization()
                case "bluetooth":
                    bluetooth = CBCentralManager(delegate:self,queue:.main,options:[CBCentralManagerOptionShowPowerAlertKey:false])
                case "network":
                    // Ask through a Bonjour service browse. No results retained or connections opened.
                    browser = NWBrowser(for:.bonjour(type:"_hermes-setup._tcp",domain:nil),using:.tcp)
                    browser?.start(queue:.main)
                case "messages","finder","system-events","mail","calendar","notes","reminders-app","contacts-app","safari","chrome":
                    let ids = ["messages":"com.apple.MobileSMS","finder":"com.apple.finder","system-events":"com.apple.systemevents","mail":"com.apple.mail","calendar":"com.apple.iCal","notes":"com.apple.Notes","reminders-app":"com.apple.reminders","contacts-app":"com.apple.AddressBook","safari":"com.apple.Safari","chrome":"com.google.Chrome"]
                    guard let id = ids[item] else { exit(64) }
                    let target = NSAppleEventDescriptor(bundleIdentifier:id)
                    DispatchQueue.global().async {
                        _ = AEDeterminePermissionToAutomateTarget(target.aeDesc, typeWildCard, typeWildCard, true)
                        finish()
                    }
                default: exit(64)
                }
                DispatchQueue.main.asyncAfter(deadline:.now()+90,execute:finish)
            }
        }

        func requestPermission(_ item:String) -> Never {
            let setup = PermissionSetup()
            let app = NSApplication.shared
            app.setActivationPolicy(.accessory)
            DispatchQueue.main.async { app.activate(ignoringOtherApps:true); setup.begin(item) }
            withExtendedLifetime(setup) { app.run() }
            exit(0)
        }
        if CommandLine.arguments.count > 1 {
            if CommandLine.arguments == [CommandLine.arguments[0], "--request-contacts"] { requestPermission("contacts") }
            guard CommandLine.arguments.count == 3, CommandLine.arguments[1] == "--permission" else {exit(64)}
            requestPermission(CommandLine.arguments[2])
        }

        // Keep the gateway and its subprocesses attached to one macOS app identity.
        let home = FileManager.default.homeDirectoryForCurrentUser
        let root = home.appendingPathComponent(".hermes")
        let cli = home.appendingPathComponent(".local/bin/hermes")
        let executablePath = [".local/bin", ".npm-global/bin", ".nix-profile/bin"].map { home.appendingPathComponent($0).path } +
            ["/etc/profiles/per-user/\(NSUserName())/bin","/run/current-system/sw/bin","/nix/var/nix/profiles/default/bin","/opt/homebrew/bin","/usr/local/bin","/usr/bin","/bin","/usr/sbin","/sbin"]
        umask(0o077)
        let fd = open(root.appendingPathComponent("logs/gateway-stdio.log").path,O_CREAT|O_APPEND|O_WRONLY|O_NOFOLLOW,0o600)
        guard fd >= 0 else {exit(1)}
        let output=FileHandle(fileDescriptor: fd,closeOnDealloc:true)
        var lastStart = Date.distantPast
        while true {
            let child = Process()
            child.executableURL=cli
            child.arguments=["--profile","default","gateway","run","--quiet","--external-supervisor"]
            child.currentDirectoryURL=root.appendingPathComponent("hermes-agent")
            var env = ProcessInfo.processInfo.environment.filter { ["TMPDIR","LANG","LC_ALL","SSH_AUTH_SOCK","__CF_USER_TEXT_ENCODING"].contains($0.key) }
            env["HOME"]=home.path
            env["USER"]=NSUserName()
            env["LOGNAME"]=NSUserName()
            env["SHELL"]="/bin/zsh"
            env["PATH"]=executablePath.joined(separator:":")
            env["HERMES_HOME"]=root.path
            child.environment=env
            child.standardInput=FileHandle.nullDevice
            child.standardOutput=output
            child.standardError=output
            let started=Date()
            do {try child.run()} catch {exit(1)}
            child.waitUntilExit()
            guard child.terminationReason == .exit,child.terminationStatus == 75,started.timeIntervalSince(lastStart)>10 else {exit(child.terminationStatus)}
            lastStart=started
            sleep(1)
        }

        SWIFT
        cat > "$bundle/Contents/Info.plist" <<'PLIST'
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
        <plist version="1.0">
        <dict>
        ${"\t"}<key>CFBundleDisplayName</key>
        ${"\t"}<string>Hermes Helper</string>
        ${"\t"}<key>CFBundleExecutable</key>
        ${"\t"}<string>HermesHelper</string>
        ${"\t"}<key>CFBundleIdentifier</key>
        ${"\t"}<string>local.deshunc.HermesHelper</string>
        ${"\t"}<key>CFBundleName</key>
        ${"\t"}<string>Hermes Helper</string>
        ${"\t"}<key>CFBundlePackageType</key>
        ${"\t"}<string>APPL</string>
        ${"\t"}<key>NSContactsUsageDescription</key>
        ${"\t"}<string>Hermes uses saved contact names to identify iMessage senders in summaries and calendar suggestions.</string>
        ${"\t"}<key>CFBundleShortVersionString</key>
        ${"\t"}<string>1.0</string>
        ${"\t"}<key>CFBundleVersion</key>
        ${"\t"}<string>1</string>
        ${"\t"}<key>NSCalendarsFullAccessUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to read calendar events and apply approved changes.</string>
        ${"\t"}<key>NSRemindersFullAccessUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to review and manage reminders.</string>
        ${"\t"}<key>NSPhotoLibraryUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to work with photos you request.</string>
        ${"\t"}<key>NSCameraUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to use the camera when requested.</string>
        ${"\t"}<key>NSMicrophoneUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to use voice features when requested.</string>
        ${"\t"}<key>NSLocationUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to answer location-based requests.</string>
        ${"\t"}<key>NSLocationWhenInUseUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to answer location-based requests.</string>
        ${"\t"}<key>NSBluetoothAlwaysUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to work with Bluetooth devices.</string>
        ${"\t"}<key>NSLocalNetworkUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to discover local services.</string>
        ${"\t"}<key>NSAppleEventsUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to control other apps for tasks you request.</string>
        ${"\t"}<key>NSAudioCaptureUsageDescription</key>
        ${"\t"}<string>Hermes Helper needs permission to work with system audio when requested.</string>
        <key>NSBonjourServices</key><array><string>_hermes-setup._tcp</string></array>
        ${"\t"}<key>LSUIElement</key>
        ${"\t"}<true/>
        </dict>
        </plist>
        PLIST
        cat > "$work/access.plist" <<'ACCESS'
        <?xml version="1.0" encoding="UTF-8"?>
        <plist version="1.0"><dict>
        <key>com.apple.security.personal-information.addressbook</key><true/>
        <key>com.apple.security.personal-information.calendars</key><true/>
        <key>com.apple.security.personal-information.photos-library</key><true/>
        <key>com.apple.security.personal-information.location</key><true/>
        <key>com.apple.security.device.audio-input</key><true/>
        <key>com.apple.security.device.camera</key><true/>
        <key>com.apple.security.device.bluetooth</key><true/>
        <key>com.apple.security.automation.apple-events</key><true/>
        </dict></plist>
        ACCESS
        digest=$(/bin/cat "$work/main.swift" "$work/access.plist" "$bundle/Contents/Info.plist" | /usr/bin/shasum -a 256)
        if [ -f "$app/Contents/Resources/build-id" ] && [ "$digest" = "$(/bin/cat "$app/Contents/Resources/build-id")" ] && /usr/bin/codesign --verify --strict "$app"; then exit 0; fi
        echo "$digest" > "$bundle/Contents/Resources/build-id"
        /usr/bin/swiftc -O "$work/main.swift" -o "$bundle/Contents/MacOS/HermesHelper"
        /usr/bin/codesign --force --options runtime --entitlements "$work/access.plist" --sign - "$bundle"
        /usr/bin/codesign --verify --strict "$bundle"
        if [ -e "$app" ]; then
          test -f "$app/Contents/Resources/build-id"
          /bin/mv "$app" "$work/previous"
        fi
        /bin/mv "$bundle" "$app" || { /bin/mv "$work/previous" "$app"; exit 1; }
        )
        fi
      '';
  launchd.agents.hermes-helper = {
    enable = true;
    config = {
      Label = "local.deshunc.hermes-helper";
      ProgramArguments = [
        "${config.home.homeDirectory}/Applications/Hermes Helper.app/Contents/MacOS/HermesHelper"
      ];
      RunAtLoad = true;
      KeepAlive.SuccessfulExit = false;
      ThrottleInterval = 20;
      ExitTimeOut = 45;
    };
  };

  # A separate userspace node for Hermes, without changing macOS routes or DNS.
  launchd.agents.hermes-tailscale = {
    enable = true;
    config = {
      Label = "local.hermes.tailscale";
      ProgramArguments = [
        "${pkgs.tailscale}/bin/tailscaled"
        "--tun=userspace-networking"
        "--statedir=${config.home.homeDirectory}/.hermes/tailscale"
        "--socket=${config.home.homeDirectory}/.hermes/tailscale/tailscaled.sock"
      ];
      RunAtLoad = true;
      KeepAlive = true;
      StandardErrorPath = "${config.home.homeDirectory}/.hermes/tailscale/daemon.log";
    };
  };

  # Local uncensored Muse Glimmer llama.cpp server (loopback only).
  launchd.agents.muse-glimmer = {
    enable = true;
    config =
      let
        root = "${config.home.homeDirectory}/.local/share/muse-glimmer";
      in
      {
        Label = "local.muse-glimmer";
        ProgramArguments = [
          "${root}/b13679/llama-b13679/llama-server"
          "-m"
          "${root}/Muse-Glimmer-1.5-30B-Uncensored-Q4_K_M.gguf"
          "--alias"
          "glimmer"
          "--offline"
          "--mmproj"
          "${root}/mmproj-Muse-Glimmer-1.5-30B-Q8_0.gguf"
          "--host"
          "127.0.0.1"
          "--port"
          "18142"
          "--api-key-file"
          "${root}/local.key"
          "--no-ui"
          "--jinja"
          "-ngl"
          "99"
          "-fa"
          "on"
          "-np"
          "1"
          "-c"
          "409600"
          "-ctk"
          "q8_0"
          "-ctv"
          "q8_0"
          "--cache-ram"
          "2048"
          "--sleep-idle-seconds"
          "300"
          "--temp"
          "1.0"
          "--top-k"
          "64"
          "--top-p"
          "0.95"
          "--min-p"
          "0"
          "--chat-template-kwargs"
          "{\"reasoning_effort\":\"low\"}"
        ];
        WorkingDirectory = root;
        RunAtLoad = true;
        KeepAlive = true;
        ThrottleInterval = 10;
        StandardOutPath = "${root}/llama.log";
        StandardErrorPath = "${root}/llama.log";
      };
  };

  # Beeper Desktop runs headless (LSUIElement=true) for local message indexing;
  # close its initial window automatically while leaving port 23373 alive.
  launchd.agents.beeper-desktop = {
    enable = true;
    config = {
      Label = "local.beeper-desktop";
      ProgramArguments = [
        "/bin/sh"
        "-c"
        ''
          if /usr/bin/pgrep -x "Beeper Desktop" >/dev/null; then
            exit 0
          fi
          /usr/bin/open -g -j -a "/Applications/Beeper Desktop.app"
          for _ in $(seq 1 30); do
            if /usr/bin/osascript -e 'tell application "System Events" to tell process "Beeper Desktop" to if exists window 1 then click button 1 of window 1' >/dev/null 2>&1; then
              exit 0
            fi
            sleep 0.5
          done
        ''
      ];
      RunAtLoad = true;
    };
  };

  launchd.agents.nix-flake-update = {
    enable = true;
    config = {
      Label = "org.nix.flake-update";
      EnvironmentVariables = {
        PATH = "/run/current-system/sw/bin:/nix/var/nix/profiles/default/bin:/usr/bin:/bin";
      };
      ProgramArguments = [
        "/bin/sh"
        "-c"
        ''
          if ! curl -s --max-time 5 https://cache.nixos.org > /dev/null 2>&1; then
            echo "No network, skipping update"
            exit 0
          fi

          cd /Users/${user}/nix-config
          nix flake update 2>&1
        ''
      ];
      StartCalendarInterval = [
        {
          Hour = 4;
          Minute = 0;
        }
      ];
      StandardOutPath = "/tmp/nix-flake-update.log";
      StandardErrorPath = "/tmp/nix-flake-update.log";
    };
  };
  # 1. Automatically write prefix = ~/.npm-global to your ~/.npmrc file
  home.file.".npmrc".text = ''
    prefix=${config.home.homeDirectory}/.npm-global
  '';

  # 2. Add the global binaries directory to your shell's PATH
  home.sessionPath = [
    "${config.home.homeDirectory}/.local/bin"
    "${config.home.homeDirectory}/.npm-global/bin"
  ];

  home.packages = with pkgs; [
    # Hermes's bundled Apple iMessage skill uses the standard imsg CLI.
    (stdenvNoCC.mkDerivation rec {
      pname = "imsg";
      version = "0.22.3";
      src = fetchurl {
        url = "https://github.com/openclaw/imsg/releases/download/v${version}/imsg-macos.zip";
        hash = "sha256-z4by9W4cWhZXlxiuVtm1g3yAHqHua7FJVXcF393bKvE=";
      };
      nativeBuildInputs = [ unzip ];
      sourceRoot = ".";
      dontFixup = true;
      installPhase = ''
        mkdir -p "$out/bin" "$out/libexec"
        cp -R imsg *.bundle "$out/libexec/"
        chmod +x "$out/libexec/imsg"
        ln -s "$out/libexec/imsg" "$out/bin/imsg"
      '';
      meta.platforms = lib.platforms.darwin;
    })
    (writeShellScriptBin "hermes-tailscale" ''
      exec ${pkgs.tailscale}/bin/tailscale --socket="$HOME/.hermes/tailscale/tailscaled.sock" "$@"
    '')
    ripgrep
    fd
    jq
    eza
    bat
    fzf
    zoxide
    lazygit
    _1password-cli
    (pkgs.writeShellScriptBin "nup" ''
      set -euo pipefail
      export PATH="/run/current-system/sw/bin:/nix/var/nix/profiles/default/bin:/usr/sbin:/usr/bin:/bin:$HOME/.npm-global/bin:$PATH"

      flake_dir="$HOME/nix-config"
      host="$(scutil --get LocalHostName)"

      cd "$flake_dir"
      nix flake update
      sudo HOSTNAME="$host" /run/current-system/sw/bin/darwin-rebuild switch --flake "path:$flake_dir" --impure

      # Auto-upgrade CLI Homebrew formulae without touching casks that may prompt for sudo.
      if [ -x /opt/homebrew/bin/brew ]; then
        /opt/homebrew/bin/brew upgrade --formula </dev/null
      fi

      branch="$(git rev-parse --abbrev-ref HEAD)"
      if [ "$branch" != "master" ]; then
        echo "Build succeeded, but current branch is '$branch' (expected 'master'); skipping auto-commit/push." >&2
        exit 0
      fi

      if [ -n "$(git status --porcelain)" ]; then
        git add -A
        git commit -m "Rebuild darwin configuration ($(date +%Y-%m-%d))"
      fi

      if [ -n "$(git rev-list --count origin/master..master 2>/dev/null || echo "")" ] && [ "$(git rev-list --count origin/master..master)" -gt 0 ]; then
        git push origin master
      fi
    '')

    nodejs
    bun
    python313

    (rust-bin.nightly.latest.default.override {
      extensions = [
        "rust-src"
        "rust-analyzer"
      ];
    })

    rust-script

    statix
    deadnix
    nixfmt-rfc-style
  ];
}
