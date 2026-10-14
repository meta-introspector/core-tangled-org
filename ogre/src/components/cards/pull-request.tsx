import { Card, Row, Col } from "../shared/layout";
import { TangledLogo } from "../shared/logo";
import { StatusBadge } from "../shared/status-badge";
import { CardHeader } from "../shared/card-header";
import { FooterStats } from "../shared/footer-stats";
import { CardFooter } from "../shared/card-footer";
import { Chip } from "../shared/chip";
import { FileDiff, RefreshCw } from "../../icons/lucide";
import { CHIP, COLORS, TYPOGRAPHY } from "../shared/constants";
import { pluralize } from "../../lib/pluralize";
import type { PullRequestCardData } from "../../validation";

const DIFF_HEIGHT = CHIP.height - 2 * (CHIP.border + CHIP.inset);

interface FilesChangedPillProps {
  filesChanged: number;
  additions: number;
  deletions: number;
}

function FilesChangedPill({
  filesChanged,
  additions,
  deletions,
}: FilesChangedPillProps) {
  return (
    <Chip paddingRight={CHIP.inset}>
      <FileDiff size={32} color={COLORS.icon} />
      <span style={{ ...TYPOGRAPHY.body, color: COLORS.text }}>
        {filesChanged} {pluralize("file", filesChanged)}
      </span>
      <Row style={{ marginLeft: 6 }}>
        <Row
          style={{
            height: DIFF_HEIGHT,
            padding: "0 10px",
            borderRadius: "10px 0 0 10px",
            backgroundColor: COLORS.diff.additions.bg,
          }}>
          <span
            style={{ ...TYPOGRAPHY.body, color: COLORS.diff.additions.text }}>
            +{additions}
          </span>
        </Row>
        <Row
          style={{
            height: DIFF_HEIGHT,
            padding: "0 10px",
            borderRadius: "0 10px 10px 0",
            backgroundColor: COLORS.diff.deletions.bg,
          }}>
          <span
            style={{ ...TYPOGRAPHY.body, color: COLORS.diff.deletions.text }}>
            -{deletions}
          </span>
        </Row>
      </Row>
    </Chip>
  );
}

interface MetricPillProps {
  value: number;
  label: string;
}

function RoundsPill({ value, label }: MetricPillProps) {
  return (
    <Chip>
      <RefreshCw size={32} color={COLORS.icon} />
      <span style={{ ...TYPOGRAPHY.body, color: COLORS.text }}>
        {value} {label}
      </span>
    </Chip>
  );
}

export function PullRequestCard(data: PullRequestCardData) {
  return (
    <Card>
      <Col style={{ gap: 48 }}>
        <Col style={{ gap: 32 }}>
          <Row style={{ justifyContent: "space-between" }}>
            <CardHeader
              avatarUrl={data.avatarUrl}
              ownerHandle={data.ownerHandle}
              repoName={data.repoName}
            />
            <StatusBadge status={data.status} />
          </Row>

          <span
            style={{
              ...TYPOGRAPHY.title,
              color: COLORS.text,
              display: "block",
              lineClamp: `2 "... #${data.pullRequestNumber}"`,
            }}>
            {data.title}
          </span>
        </Col>

        <Row style={{ gap: 16 }}>
          <FilesChangedPill
            filesChanged={data.filesChanged}
            additions={data.additions}
            deletions={data.deletions}
          />
          <RoundsPill value={data.rounds} label={data.rounds <= 1 ? `round` : `rounds`} />
        </Row>
      </Col>

      <CardFooter>
        <FooterStats
          createdAt={data.createdAt}
          authorHandle={data.authorHandle}
          authorAvatarUrl={data.authorAvatarUrl}
          reactionCount={data.reactionCount}
          commentCount={data.commentCount}
        />
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
