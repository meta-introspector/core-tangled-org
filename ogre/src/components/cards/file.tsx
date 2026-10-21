import { Card, Row, Col } from "../shared/layout";
import { TangledLogo } from "../shared/logo";
import { CardHeader } from "../shared/card-header";
import { StatItem } from "../shared/stat-item";
import { CardFooter } from "../shared/card-footer";
import { COLORS, TYPOGRAPHY } from "../shared/constants";
import { Code, FileCode, GitBranch } from "../../icons/lucide";
import { pluralize } from "../../lib/pluralize";
import type { FileCardData } from "../../validation";

const MAX_DIR_CHARS = 30;

function splitPath(path: string) {
  const index = path.lastIndexOf("/");
  return index === -1
    ? { dir: "", name: path }
    : { dir: path.slice(0, index + 1), name: path.slice(index + 1) };
}

function shortenDir(dir: string): string {
  if (dir.length <= MAX_DIR_CHARS) return dir;
  const segments = dir.split("/").filter(Boolean);
  let kept = "";
  for (let i = segments.length - 1; i >= 0; i--) {
    const next = `${segments[i]}/${kept}`;
    if (next.length + 2 > MAX_DIR_CHARS) break;
    kept = next;
  }
  return `…/${kept}`;
}

export function FileCard(data: FileCardData) {
  const { dir, name } = splitPath(data.path);
  return (
    <Card>
      <Col style={{ gap: 32 }}>
        <CardHeader
          avatarUrl={data.avatarUrl}
          ownerHandle={data.ownerHandle}
          repoName={data.repoName}
        />
        <Row
          style={{
            ...TYPOGRAPHY.title,
            flexWrap: "wrap",
            alignItems: "baseline",
          }}>
          <span style={{ color: COLORS.textMuted }}>{shortenDir(dir)}</span>
          <span style={{ color: COLORS.text }}>{name}</span>
        </Row>
      </Col>

      <CardFooter>
        <Row style={{ gap: 36 }}>
          <StatItem Icon={GitBranch} value={data.ref} />
          <StatItem
            Icon={Code}
            value={`${data.lineCount} ${pluralize("line", data.lineCount)}`}
          />
          {data.sizeLabel ? (
            <StatItem Icon={FileCode} value={data.sizeLabel} />
          ) : null}
        </Row>
        <TangledLogo />
      </CardFooter>
    </Card>
  );
}
