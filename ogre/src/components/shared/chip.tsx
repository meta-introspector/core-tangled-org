import type { ComponentChildren } from "preact";
import { Row } from "./layout";
import { CHIP, COLORS } from "./constants";

interface ChipProps {
  children?: ComponentChildren;
  paddingLeft?: number;
  paddingRight?: number;
}

export function Chip({
  children,
  paddingLeft = 22,
  paddingRight = 22,
}: ChipProps) {
  return (
    <div
      style={{
        display: "flex",
        height: CHIP.height,
        padding: CHIP.border,
        borderRadius: CHIP.radius,
        backgroundColor: COLORS.chip.background,
        backgroundImage: COLORS.chip.stroke,
        boxShadow: COLORS.chip.shadow,
      }}>
      <Row
        style={{
          flexGrow: 1,
          gap: 14,
          paddingLeft,
          paddingRight,
          borderRadius: CHIP.radius - CHIP.border,
          backgroundColor: COLORS.chip.background,
          boxShadow: COLORS.chip.innerShadow,
        }}>
        {children}
      </Row>
    </div>
  );
}
