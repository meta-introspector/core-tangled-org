import { Card, Row, Col } from "../shared/layout";
import { TangledLogo } from "../shared/logo";
import { StatItem } from "../shared/stat-item";
import { CardFooter } from "../shared/card-footer";
import { FooterStats } from "../shared/footer-stats";
import { CodePanel } from "../shared/code-panel";
import { CARD, COLORS, FOOTER_HEIGHT, TYPOGRAPHY, heading } from "../shared/constants";
import { Code, LineSquiggle } from "../../icons/lucide";
import { fitFontSize } from "../../lib/fit";
import { pluralize } from "../../lib/pluralize";
import type { StringCardData } from "../../validation";

const BODY_HEIGHT = CARD.height - CARD.padding - FOOTER_HEIGHT;

export function StringCard(data: StringCardData) {
  const fontSize = fitFontSize(data.filename, 470, 64, 36, 0.55);
  return (
    <Card style={{ overflow: "hidden" }}>
      <Row style={{ gap: 48, alignItems: "flex-start", height: BODY_HEIGHT }}>
        <Col style={{ gap: 24, width: 480, flexShrink: 0, paddingTop: 8 }}>
          <LineSquiggle size={48} color={COLORS.icon} />
          <div
            style={{
              ...heading(fontSize, 1.1, 500),
              color: COLORS.text,
              display: "block",
              lineClamp: 2,
            }}>
            {data.filename}
          </div>
          {data.description ? (
            <div
              style={{
                ...TYPOGRAPHY.body,
                lineHeight: 1.35,
                color: COLORS.textSecondary,
                display: "block",
                lineClamp: 3,
              }}>
              {data.description}
            </div>
          ) : null}
        </Col>
        <div style={{ display: "flex", width: 720, marginRight: -120 }}>
          <CodePanel lines={data.preview} maxLines={9} height={410} />
        </div>
      </Row>

      <CardFooter>
        <Row style={{ gap: 36 }}>
          <FooterStats
            createdAt={data.createdAt}
            authorHandle={data.ownerHandle}
            authorAvatarUrl={data.avatarUrl}
          />
          <StatItem
            Icon={Code}
            value={`${data.lineCount} ${pluralize("line", data.lineCount)}`}
          />
        </Row>
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
