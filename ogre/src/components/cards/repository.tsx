import { Card, Row, Col } from "../shared/layout";
import { Avatar } from "../shared/avatar";
import { LanguageCircles } from "../shared/language-circles";
import { Metrics } from "../shared/metrics";
import { TangledLogo } from "../shared/logo";
import { FooterStats } from "../shared/footer-stats";
import { CardFooter } from "../shared/card-footer";
import { COLORS, TYPOGRAPHY } from "../shared/constants";
import type { RepositoryCardData } from "../../validation";

const CHAR_WIDTH = 0.51;

function repoNameFontSize(name: string): number {
  // Available width ~756px
  const maxSize = TYPOGRAPHY.repoName.fontSize;
  const fitted = Math.floor(756 / (name.length * CHAR_WIDTH));
  return Math.min(maxSize, Math.max(fitted, 48));
}

export function RepositoryCard(data: RepositoryCardData) {
  const fontSize = repoNameFontSize(data.repoName);
  return (
    <Card>
      <div
        style={{
          display: "flex",
          position: "absolute",
          right: -380,
          top: -380,
        }}>
        <LanguageCircles width={760} languages={data.languages} />
      </div>

      <Col style={{ gap: 56 }}>
        <Col style={{ gap: 20, maxWidth: 756 }}>
          <div
            style={{
              ...TYPOGRAPHY.repoName,
              fontSize,
              letterSpacing: -0.04 * fontSize,
              color: COLORS.text,
            }}>
            {data.repoName}
          </div>

          <Row style={{ gap: 16 }}>
            <Avatar src={data.avatarUrl} size={56} />
            <span
              style={{ ...TYPOGRAPHY.ownerHandle, color: COLORS.text }}>
              {data.ownerHandle}
            </span>
          </Row>
        </Col>

        <Metrics stars={data.stars} pulls={data.pulls} issues={data.issues} />
      </Col>

      <CardFooter>
        <FooterStats createdAt={data.createdAt} />

        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
