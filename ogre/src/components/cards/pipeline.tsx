import { Card, Row, Col } from "../shared/layout";
import { TangledLogo } from "../shared/logo";
import { CardHeader } from "../shared/card-header";
import { StatItem } from "../shared/stat-item";
import { FooterStats } from "../shared/footer-stats";
import { CardFooter } from "../shared/card-footer";
import { IconChip } from "../shared/chip";
import { Badge } from "../shared/status-badge";
import { COLORS, TYPOGRAPHY } from "../shared/constants";
import {
  Ban,
  CircleCheck,
  CircleDashed,
  CircleX,
  GitBranch,
  GitCommitHorizontal,
  GitPullRequest,
  Loader,
  Play,
  Timer,
  type LucideIcon,
} from "../../icons/lucide";
import { formatDuration } from "../../lib/format";
import type { PipelineCardData } from "../../validation";

const STATUS_CONFIG: Record<
  PipelineCardData["status"],
  { Icon: LucideIcon; label: string }
> = {
  success: { Icon: CircleCheck, label: "Success" },
  failed: { Icon: CircleX, label: "Failed" },
  running: { Icon: Loader, label: "Running" },
  pending: { Icon: CircleDashed, label: "Pending" },
  timeout: { Icon: Timer, label: "Timed out" },
  cancelled: { Icon: Ban, label: "Cancelled" },
};

function triggerChip(trigger: PipelineCardData["trigger"]) {
  switch (trigger.kind) {
    case "push":
      return { Icon: GitBranch, label: trigger.ref };
    case "pull_request":
      return { Icon: GitPullRequest, label: `${trigger.source} → ${trigger.ref}` };
    case "manual":
      return { Icon: Play, label: "manual" };
  }
}

function Connector() {
  return (
    <div
      style={{
        display: "flex",
        width: 40,
        height: 3,
        backgroundColor: COLORS.rule,
      }}
    />
  );
}

export function PipelineCard(data: PipelineCardData) {
  const status = STATUS_CONFIG[data.status];
  const trigger = triggerChip(data.trigger);
  return (
    <Card>
      <Col style={{ gap: 48 }}>
        <Col style={{ gap: 32 }}>
          <CardHeader
            avatarUrl={data.avatarUrl}
            ownerHandle={data.ownerHandle}
            repoName={data.repoName}
          />
          <div
            style={{
              ...TYPOGRAPHY.title,
              color: COLORS.text,
              display: "block",
              lineClamp: 1,
            }}>
            {data.workflow}
          </div>
        </Col>

        <Row>
          <IconChip Icon={trigger.Icon}>{trigger.label}</IconChip>
          <Connector />
          <IconChip Icon={GitCommitHorizontal}>{data.shortHash}</IconChip>
          <Connector />
          <Badge
            Icon={status.Icon}
            label={status.label}
            bg={COLORS.status[data.status].bg}
          />
        </Row>
      </Col>

      <CardFooter>
        <Row style={{ gap: 36 }}>
          {data.durationMs > 0 ? (
            <StatItem Icon={Timer} value={formatDuration(data.durationMs)} />
          ) : null}
          <FooterStats createdAt={data.createdAt} />
        </Row>
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
