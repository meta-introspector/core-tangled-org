{attic-server}:
attic-server.overrideAttrs (old: {
  patches = (old.patches or []) ++ [./attic-server/delete-paths.patch];
})
