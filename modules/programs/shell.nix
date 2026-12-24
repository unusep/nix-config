{ pkgs, ... }: {
  programs.zsh = {
    enable = true;
    # Use macOS's built-in /bin/zsh instead of installing a duplicate Nix zsh.
    package = pkgs.emptyDirectory;
    enableCompletion = true;
    oh-my-zsh = {
      enable = true;
      plugins = [ "git" "sudo" "vi-mode" ];
      theme = "robbyrussell";
    };
    shellAliases = {
      ls = "eza --icons";
      ll = "eza -l --icons --git -a";
      v = "nvim";
      nix-up = "nup";
    };
    initContent = ''
      bindkey -v

      eval "$(/opt/homebrew/bin/brew shellenv zsh)"

      eval "$(zoxide init zsh)"

      eval "$(direnv hook zsh)"
    '';
  };
}
