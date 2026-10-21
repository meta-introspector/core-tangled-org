import { Row } from "./layout";
import { Avatar } from "./avatar";
import { COLORS, TYPOGRAPHY } from "./constants";
import { shrinkToFit } from "../../lib/fit";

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
  const fontSize = shrinkToFit(
    `${ownerHandle} / ${repoName}`,
    TYPOGRAPHY.cardHeader.fontSize,
    32,
    24,
  );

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
