{
  lib,
  shuttle,
  writeScript,
  writeShellScript,
  writeText,
  python3,
  spindleRegistry,
}: let
  nixConf = writeText "nix.conf" ''
    # mirror nix/microvm/base.nix and nix/modules/shuttle.nix
    experimental-features = nix-command flakes
    trusted-users = root spindle-workflow
    allowed-users = spindle-workflow
    post-build-hook = /usr/libexec/spindle-post-build-hook
    # keep build sandboxes on the /workspace disk, not the RAM-backed root tmpfs
    build-dir = /workspace/.nix/build
    nix-path = nixpkgs=flake:nixpkgs
    !include /run/spindle/nix.conf
  '';

  registry = writeText "registry.json" (builtins.toJSON {
    version = 2;
    flakes =
      lib.mapAttrsToList (id: to: {
        exact = true;
        from = {
          inherit id;
          type = "indirect";
        };
        inherit to;
      })
      spindleRegistry;
  });

  postBuildHook = writeText "spindle-post-build-hook" ''
    #!/bin/sh
    set -f

    if [ -z "''${OUT_PATHS:-}" ]; then
      exit 0
    fi

    # OUT_PATHS is intentionally split into individual store paths
    exec shuttle enqueue-built-paths $OUT_PATHS
  '';

  systemInit = identity:
    writeScript "spindle-system-init.sh" ''
      #!/bin/sh
      set -eu

      # setup xdg runtime dir, podman eg. needs it
      install -d -m 0700 -o spindle-workflow -g spindle-workflow /run/user/970

      tools_device=
      for serial in /sys/class/block/vd*/serial; do
        [ -r "$serial" ] || continue
        [ "$(cat "$serial")" = spindle-tools ] || continue
        if [ -n "$tools_device" ]; then
          echo "multiple spindle-tools disks" >&2
          exit 1
        fi
        block="''${serial%/serial}"
        tools_device="/dev/''${block##*/}"
      done
      if [ ! -b "$tools_device" ]; then
        echo "spindle-tools disk not found" >&2
        exit 1
      fi

      mkdir -p /run/spindle-tools
      mount -t squashfs -o ro,nodev,nosuid "$tools_device" /run/spindle-tools
      if [ "$(cat /run/spindle-tools/identity)" != '${identity}' ]; then
        echo "spindle-tools disk does not match the image" >&2
        exit 1
      fi

      mount -t ext4 /dev/vdb /workspace
      install -d -o spindle-workflow -g spindle-workflow /workspace /workspace/repo
      install -d /workspace/.nix/rw-store /workspace/.nix/rw-store-work /workspace/.nix/build
      mount -t overlay overlay \
        -o nodev,nosuid,lowerdir=/run/spindle-tools/store,upperdir=/workspace/.nix/rw-store,workdir=/workspace/.nix/rw-store-work \
        /nix/store

      test -s /run/spindle-tools/registration
      test -s /run/spindle-tools/store-paths
      /usr/local/bin/nix-store --store local --load-db < /run/spindle-tools/registration
      roots=/nix/var/nix/gcroots/spindle-tools
      install -d "$roots"
      while IFS= read -r path; do
        ln -s "$path" "$roots/''${path##*/}"
      done < /run/spindle-tools/store-paths

      busybox ip link set lo up
      busybox ip link set eth0 up
      busybox ip addr add 10.0.3.15/24 dev eth0
      busybox ip route add default via 10.0.3.2
    '';
in {
  # roots behind the leaked emudhra intermediates, nothing in the guest should trust them
  distrustedRoots = ./spindle-distrusted-roots/roots;

  # fails the build if a copy is left anywhere else in the rootfs
  distrustRoots = writeShellScript "distrust-roots" ''
    exec ${python3.interpreter} ${./spindle-distrusted-roots/distrust-roots.py} \
      --roots ${./spindle-distrusted-roots/roots} "$@"
  '';

  setupRootfs = identity:
    writeShellScript "setup-rootfs" ''
      set -eu

      rootfs="$1"
      shift

      install -D -m 0755 ${shuttle}/bin/shuttle "$rootfs"/usr/bin/shuttle
      install -D -m 0644 ${nixConf} "$rootfs"/etc/nix/nix.conf
      install -D -m 0644 ${registry} "$rootfs"/etc/nix/registry.json
      install -D -m 0755 ${postBuildHook} "$rootfs"/usr/libexec/spindle-post-build-hook
      install -D -m 0755 ${systemInit identity} "$rootfs"/sbin/spindle-system-init
      mkdir -p "$rootfs"/nix/store

      echo "spindle-microvm" > "$rootfs"/etc/hostname
      printf 'nameserver 127.0.0.1\n' > "$rootfs"/etc/resolv.conf

      echo "spindle-workflow:x:970:970:spindle workflow:/workspace:/bin/sh" >> "$rootfs"/etc/passwd
      echo "spindle-workflow:x:970:" >> "$rootfs"/etc/group
      echo "spindle-workflow:!::0:::::" >> "$rootfs"/etc/shadow
      mkdir -p "$rootfs"/workspace

      # subordinate id ranges so the workflow user can run rootless containers
      # (podman/buildah): without these, user-namespace id mapping falls back to a
      # single 970->0 map and any layer that chowns to another uid fails. the range
      # is well clear of 970 and the 30000-block nixbld users.
      echo "spindle-workflow:100000:65536" >> "$rootfs"/etc/subuid
      echo "spindle-workflow:100000:65536" >> "$rootfs"/etc/subgid

      # setup nix build users for the daemon
      members=""
      for i in $(seq 1 8); do
        echo "nixbld$i:x:$((30000 + i)):30000:nix build user $i:/var/empty:/sbin/nologin" >> "$rootfs"/etc/passwd
        echo "nixbld$i:!::0:::::" >> "$rootfs"/etc/shadow
        members="$members''${members:+,}nixbld$i"
      done
      echo "nixbld:x:30000:$members" >> "$rootfs"/etc/group
    '';

  linkGuestTools = writeShellScript "link-guest-tools" ''
    set -eu
    rootfs="$1"
    shift
    mkdir -p "$rootfs"/usr/local/bin
    for pkg in "$@"; do
      for bin in "$pkg/bin/"*; do
        [[ -e "$bin" ]] || continue
        ln -sf "$bin" "$rootfs/usr/local/bin/''${bin##*/}"
      done
    done
  '';

  verifyRootfs = writeShellScript "verify-spindle-rootfs" ''
    exec ${python3.interpreter} ${./spindle-verify-rootfs.py} "$@"
  '';
}
