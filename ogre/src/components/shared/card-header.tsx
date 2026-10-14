import { Row } from "./layout";
import { Avatar } from "./avatar";
import { COLORS, TYPOGRAPHY } from "./constants";

interface CardHeaderProps {
  avatarUrl?: string;
  ownerHandle: string;
  repoName: string;
}

export function CardHeader({
  avatarUrl,
  ownerHandle,
  repoName,
}: CardHeaderProps) {
  const text = `${ownerHandle} / ${repoName}`;
  const BASE_SIZE = TYPOGRAPHY.cardHeader.fontSize;
  const MAX_CHARS = 32;
  const fontSize =
    text.length > MAX_CHARS
      ? Math.max(24, Math.floor((BASE_SIZE * MAX_CHARS) / text.length))
      : BASE_SIZE;

  return (
    <Row style={{ gap: 16 }}>
      <Avatar src={avatarUrl} size={56} />
      <span
        style={{
          ...TYPOGRAPHY.cardHeader,
          fontSize,
          letterSpacing: -0.01 * fontSize,
          color: COLORS.textSecondary,
        }}>
        {ownerHandle}
        <span style={{ color: COLORS.textMuted, margin: "0 0.3em" }}>/</span>
        <span style={{ color: COLORS.text }}>{repoName}</span>
      </span>
    </Row>
  );
}
