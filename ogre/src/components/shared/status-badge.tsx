import { Row } from "./layout";
import { CircleDot, Ban, GitMerge, type LucideIcon } from "../../icons/lucide";
import { CHIP, COLORS, TYPOGRAPHY } from "./constants";

function capitalize(text: string) {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const STATUS_CONFIG = {
  open: {
    Icon: CircleDot,
    bg: COLORS.status.open.bg,
  },
  closed: {
    Icon: Ban,
    bg: COLORS.status.closed.bg,
  },
  merged: {
    Icon: GitMerge,
    bg: COLORS.status.merged.bg,
  },
} as const;

interface StatusBadgeProps {
  status: "open" | "closed" | "merged";
}

export function StatusBadge({ status }: StatusBadgeProps) {
  const config = STATUS_CONFIG[status];
  return <Badge Icon={config.Icon} label={capitalize(status)} bg={config.bg} />;
}

interface BadgeProps {
  Icon: LucideIcon;
  label: string;
  bg: string;
}

export function Badge({ Icon, label, bg }: BadgeProps) {
  return (
    <Row
      style={{
        gap: 12,
        height: CHIP.height,
        padding: "0 24px 0 20px",
        borderRadius: CHIP.radius,
        backgroundColor: bg,
        boxShadow: `${COLORS.chip.shadow}, ${COLORS.chip.innerShadow}`,
      }}>
      <Icon size={36} color={COLORS.status.text} />
      <span style={{ ...TYPOGRAPHY.status, color: COLORS.status.text }}>
        {label}
      </span>
    </Row>
  );
}
