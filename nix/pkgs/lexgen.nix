{
  buildGoModule,
  indigo,
}:
buildGoModule {
  pname = "lexgen";
  version = "0.1.0";
  src = indigo;
  subPackages = ["cmd/lexgen"];
  vendorHash = "sha256-VbDrcN4r5b7utRFQzVsKgDsVgdQLSXl7oZ5kdPA/huw=";
  doCheck = false;
  # upstream names files by the last two nsid segments, so org.tangled.temp.git.getBranch and
  # org.tangled.git.getBranch both land on gitgetBranch.go and one silently overwrites the other
  postPatch = ''
    substituteInPlace lex/schema.go \
      --replace-fail 'return p[len(p)-2] + p[len(p)-1]' 'return strings.Join(p[2:], "")'
  '';
}
