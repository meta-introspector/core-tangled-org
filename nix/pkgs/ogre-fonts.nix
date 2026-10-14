{
  runCommandLocal,
  timeless-fonts-src,
}:
runCommandLocal "ogre-fonts" {} ''
  mkdir -p $out
  cp -f ${timeless-fonts-src}/Sans-Grotesk/static/otf/TimelessSans-GroteskRegular.otf $out/
  cp -f ${timeless-fonts-src}/Sans-Grotesk/static/otf/TimelessSans-GroteskMedium.otf $out/
  cp -f ${timeless-fonts-src}/LICENSE.pdf $out/
''
