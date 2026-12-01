import { Card, Row, Col } from "../shared/layout";
import { Avatar } from "../shared/avatar";
import { TangledLogo } from "../shared/logo";
import { StatItem } from "../shared/stat-item";
import { FooterStats } from "../shared/footer-stats";
import { CardFooter } from "../shared/card-footer";
import { COLORS, TYPOGRAPHY, heading } from "../shared/constants";
import { Person } from "../../icons/tangled";
import { fitFontSize, shrinkToFit } from "../../lib/fit";
import type { TagCardData } from "../../validation";

function summary(message?: string) {
  return message
    ?.split("\n")
    .map((line) => line.trim())
    .find((line) => line.length > 0);
}

export function TagCard(data: TagCardData) {
  const nameSize = fitFontSize(data.name, 1100, 160, 64);
  const repoSize = shrinkToFit(
    `${data.ownerHandle}/${data.repoName}`,
    TYPOGRAPHY.ownerHandle.fontSize,
    28,
    28,
  );
  const message = summary(data.message);

  return (
    <Card>
      <Col style={{ gap: 24 }}>
        <div
          style={{
            ...heading(nameSize, 1, 500),
            color: COLORS.text,
            display: "block",
            lineClamp: 1,
          }}>
          {data.name}
        </div>

        <Row style={{ gap: 16 }}>
          <Avatar src={data.avatarUrl} size={56} />
          <span
            style={{
              ...TYPOGRAPHY.ownerHandle,
              fontSize: repoSize,
              letterSpacing: -0.04 * repoSize,
              color: COLORS.textSecondary,
            }}>
            {data.ownerHandle}
            <span style={{ color: COLORS.textMuted, margin: "0 0.25em" }}>/</span>
            <span style={{ color: COLORS.text }}>{data.repoName}</span>
          </span>
        </Row>

        {message ? (
          <div
            style={{
              ...TYPOGRAPHY.body,
              fontSize: 36,
              lineHeight: 1.35,
              color: COLORS.textSecondary,
              display: "block",
              lineClamp: 1,
              marginTop: 8,
            }}>
            {message}
          </div>
        ) : null}
      </Col>

      <CardFooter>
        <Row style={{ gap: 36 }}>
          {data.taggerName ? <StatItem Icon={Person} value={data.taggerName} /> : null}
          <FooterStats createdAt={data.createdAt} />
        </Row>
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
