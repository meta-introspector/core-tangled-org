import { Row } from "./layout";
import { COLORS, TYPOGRAPHY } from "./constants";
import type { IconComponent } from "../../icons/tangled";

interface StatItemProps {
  Icon: IconComponent;
  value: string | number;
}

export function StatItem({ Icon, value }: StatItemProps) {
  return (
    <Row style={{ gap: 14 }}>
      <Icon size={32} color={COLORS.icon} />
      <span style={{ ...TYPOGRAPHY.body, color: COLORS.textSecondary }}>
        {value}
      </span>
    </Row>
  );
}
