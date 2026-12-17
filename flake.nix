{
  description = "Dopamisk: a free EVE Online companion";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };

        runtimeLibs = with pkgs; [
          libGL
          wayland
          libxkbcommon
          xorg.libX11
          xorg.libxcb
          xorg.libXcursor
          xorg.libXrandr
          xorg.libXi
        ];

        runtimeTools = [ pkgs.wmctrl ];
      in
      {
        devShells.default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            rustfmt
            clippy
            rust-analyzer
            pkg-config
          ];

          # fontconfig and freetype: only for the build of the region map
          # (`--features map`), which probes them with pkg-config.
          buildInputs = runtimeLibs ++ runtimeTools ++ [ pkgs.fontconfig pkgs.freetype ];

          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;

          shellHook = ''
            echo "dopamisk dev shell — rustc $(rustc --version | cut -d' ' -f2), wmctrl on PATH"
          '';
        };
      });
}
