import { Card, Row, Col } from "../shared/layout";
import { Avatar } from "../shared/avatar";
import { TangledLogo } from "../shared/logo";
import { StatItem } from "../shared/stat-item";
import { CardFooter } from "../shared/card-footer";
import { COLORS, TYPOGRAPHY, heading } from "../shared/constants";
import { FolderGit2, Star, Users } from "../../icons/lucide";
import { fitFontSize } from "../../lib/fit";
import { pluralize } from "../../lib/pluralize";
import type { ProfileCardData } from "../../validation";

const BARS_HEIGHT = 150;

function ActivityBars({ values }: { values: number[] }) {
  const max = Math.max(1, ...values);
  return (
    <Row
      style={{
        gap: 10,
        alignItems: "flex-end",
        height: BARS_HEIGHT,
        width: "100%",
      }}>
      {values.map((value, i) => (
        <div
          key={i}
          style={{
            display: "flex",
            flex: 1,
            height: Math.max(8, (value / max) * BARS_HEIGHT),
            borderRadius: 8,
            backgroundColor: value === 0 ? COLORS.surface : COLORS.text,
            opacity: value === 0 ? 1 : 0.25 + 0.75 * (value / max),
          }}
        />
      ))}
    </Row>
  );
}

const axisLabel = {
  ...TYPOGRAPHY.metricLabel,
  textTransform: "none",
  color: COLORS.textMuted,
} as const;

export function ProfileCard(data: ProfileCardData) {
  const fontSize = fitFontSize(data.handle, 900, 72, 40);
  return (
    <Card>
      <Col style={{ gap: 36 }}>
        <Row style={{ gap: 24 }}>
          <Avatar src={data.avatarUrl} size={120} />
          <Col style={{ gap: 10, flex: 1 }}>
            <div
              style={{
                ...heading(fontSize, 1.05, 500),
                color: COLORS.text,
                display: "block",
                lineClamp: 1,
              }}>
              {data.handle}
            </div>
            {data.description ? (
              <div
                style={{
                  ...TYPOGRAPHY.body,
                  fontSize: 30,
                  lineHeight: 1.35,
                  color: COLORS.textSecondary,
                  display: "block",
                  lineClamp: 1,
                }}>
                {data.description}
              </div>
            ) : null}
          </Col>
        </Row>

        {data.activity.length > 0 ? (
          <Col style={{ gap: 12 }}>
            <ActivityBars values={data.activity} />
            <Row style={{ justifyContent: "space-between" }}>
              <span style={axisLabel}>
                {data.activity.length} {pluralize("month", data.activity.length)} ago
              </span>
              <span style={axisLabel}>now</span>
            </Row>
          </Col>
        ) : null}
      </Col>

      <CardFooter>
        <Row style={{ gap: 36 }}>
          <StatItem
            Icon={Users}
            value={`${data.followers} ${pluralize("follower", data.followers)}`}
          />
          <StatItem
            Icon={FolderGit2}
            value={`${data.repos} ${pluralize("repo", data.repos)}`}
          />
          <StatItem Icon={Star} value={data.stars} />
        </Row>
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
