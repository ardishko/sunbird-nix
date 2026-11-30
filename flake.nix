{
  description = "Phoenix with the Sunbird loader, packaged for NixOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux"; # Phoenix only ships linux-x64
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true; # Phoenix and the Sunbird loader are unfree binaries
      };
      sources = builtins.fromJSON (builtins.readFile ./sources.json);
    in
    {
      packages.${system} = rec {
        phoenix = pkgs.callPackage ./packages/phoenix.nix { inherit sources; };
        sunbird-loader = pkgs.callPackage ./packages/sunbird-loader.nix { inherit sources; };
        phoenix-overlay-toggler = pkgs.callPackage ./packages/phoenix-overlay-toggler.nix {
          inherit sources;
        };
        sunbird = pkgs.callPackage ./packages/sunbird.nix { inherit phoenix sunbird-loader; };
        sunbird-mutable = sunbird.override { loaderMode = "mutable"; };
        default = sunbird;
      };

      apps.${system} = {
        default = {
          type = "app";
          program = "${self.packages.${system}.sunbird}/bin/sunbird";
        };
        gate-only = {
          type = "app";
          program = "${self.packages.${system}.sunbird}/bin/sunbird-gate-only";
        };
        phoenix = {
          type = "app";
          program = "${self.packages.${system}.phoenix}/bin/phoenix";
        };
      };

      overlays.default = final: prev: {
        inherit (self.packages.${system})
          phoenix
          sunbird-loader
          phoenix-overlay-toggler
          sunbird
          sunbird-mutable
          ;
      };

      nixosModules.default = import ./nix/nixos/sunbird.nix {
        inherit (self.packages.${system}) sunbird phoenix-overlay-toggler;
      };

      homeManagerModules.default = import ./nix/home-manager/sunbird.nix {
        inherit (self.packages.${system}) sunbird phoenix-overlay-toggler;
      };
      homeModules.default = self.homeManagerModules.default; # newer HM naming

      formatter.${system} = pkgs.nixfmt;
    };
}
