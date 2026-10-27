import { avatarWidths } from "../../web/src/lib/avatarWidths.ts";

export const widthFor = (size) => {
  if (size === "tiny") return 32;
  return avatarWidths.includes(Number(size)) ? Number(size) : null;
};
