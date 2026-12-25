{ ... }: {
  home.file.".config/kanata/kanata.kbd" = {
    force = true;
    text = ''
      (defcfg
        process-unmapped-keys yes
        tap-hold-require-prior-idle 150
      )

      (defsrc
        caps a s d f j k l ;
      )

      (defvar
        tap-time 180
        hold-time 200
      )

      (defalias
        ;; Hold-trigger-on-release without bilateral filtering:
        ;; - Fast typing rolls (first key released before second) output letters.
        ;; - Same-hand shortcuts (e.g. Cmd+C, Cmd+S, Cmd+W) still work.
        ;; - tap-hold-require-prior-idle 150 prevents misfires during fast typing streaks.
        a (tap-hold-release $tap-time $hold-time a lctl)
        s (tap-hold-release $tap-time $hold-time s lalt)
        d (tap-hold-release $tap-time $hold-time d lmet)
        f (tap-hold-release $tap-time $hold-time f lsft)
        j (tap-hold-release $tap-time $hold-time j rsft)
        k (tap-hold-release $tap-time $hold-time k rmet)
        l (tap-hold-release $tap-time $hold-time l ralt)
        ; (tap-hold-release $tap-time $hold-time ; rctl)
      )

      (deflayer base
        bspc @a @s @d @f @j @k @l @;
      )
    '';
  };
}
