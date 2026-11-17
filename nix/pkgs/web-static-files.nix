{
  runCommandLocal,
  timeless-fonts-src,
  ibm-plex-mono-src,
  dolly,
}:
runCommandLocal "web-static-files" {} ''
  mkdir -p $out/{fonts,logos}

  cp -f ${timeless-fonts-src}/Sans-Grotesk/TimelessSansVF.woff2 $out/fonts/
  cp -f ${timeless-fonts-src}/Sans-Grotesk/static/woff2/TimelessSans-Grotesk*Italic.woff2 $out/fonts/
  cp -f ${ibm-plex-mono-src}/fonts/complete/woff2/IBMPlexMono*.woff2 $out/fonts/

  ${dolly}/bin/dolly -output $out/logos/dolly.png -size 180 -color "#fafafa" -background "#141414" -padding 12.5
  ${dolly}/bin/dolly -output $out/logos/dolly.ico -size 48 -color "#fafafa" -background "#141414" -padding 12.5
  ${dolly}/bin/dolly -output $out/logos/dolly.svg -color currentColor
  ${dolly}/bin/dolly -output $out/logos/logotype.svg -kind logotype -color currentColor
''
