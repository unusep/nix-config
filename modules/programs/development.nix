{ pkgs, ... }: {
  # General development tooling that should be reproducible through Nix.
  home.packages = with pkgs; [
    # Apple/macOS app development helpers. Xcode/CLT themselves are still
    # installed and licensed outside Nix, but these CLIs are Nix-managed.
    xcodes
    xcodegen
    xcbeautify
    swiftformat
    swiftlint
    tuist
    ios-deploy
    create-dmg
    mas

    # Build tooling and native dependencies commonly needed on macOS.
    pkg-config
    cmake
    ninja
    gnumake
    openssl
    sqlite
    libiconv
    zlib
    protobuf
    grpcurl
    entr
    just

    # Language/tooling basics for project work.
    go
    gopls
    pnpm
    yarn
    wrangler
    ruff
    pyright
    typescript-language-server
    vscode-langservers-extracted
    lua-language-server
    marksman
    taplo
    yaml-language-server
    shellcheck
    shfmt
    nil
    nixd

    (writeShellApplication {
      name = "macos-dev-check";
      text = ''
        echo "== Apple developer tools =="
        if xcode-select -p >/dev/null 2>&1; then
          echo "developer dir: $(xcode-select -p)"
        else
          echo "developer dir: missing; run: xcode-select --install"
        fi

        if xcrun --find clang >/dev/null 2>&1; then
          echo "clang: $(xcrun --find clang)"
        else
          echo "clang: missing"
        fi

        if xcrun --sdk macosx --show-sdk-path >/dev/null 2>&1; then
          echo "macOS SDK: $(xcrun --sdk macosx --show-sdk-path)"
          echo "SDK version: $(xcrun --sdk macosx --show-sdk-version)"
        else
          echo "macOS SDK: missing"
        fi

        if xcodebuild -version >/dev/null 2>&1; then
          echo "xcodebuild: $(xcodebuild -version | tr '\n' ' ')"
        else
          echo "xcodebuild: full Xcode not active (CLT-only is fine for CLI dev)"
        fi

        echo
        echo "== Nix-managed tools =="
        for tool in xcodegen xcbeautify swiftformat swiftlint tuist pkg-config cmake ninja just direnv watchman nixd nil; do
          if command -v "$tool" >/dev/null 2>&1; then
            printf '%-16s %s\n' "$tool:" "$(command -v "$tool")"
          else
            printf '%-16s missing\n' "$tool:"
          fi
        done
      '';
    })
  ];

  programs.direnv = {
    enable = true;
    # shell.nix already installs the zsh hook explicitly; keep one hook only.
    enableZshIntegration = false;
    nix-direnv.enable = true;
  };

  programs.zsh.shellAliases = {
    dev-check = "macos-dev-check";
  };
}
