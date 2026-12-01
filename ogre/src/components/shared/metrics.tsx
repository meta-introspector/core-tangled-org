import { Row, Col } from "./layout";
import { COLORS, TYPOGRAPHY } from "./constants";
import { Issue, Pull, Star, type IconComponent } from "../../icons/tangled";
import { pluralize } from "../../lib/pluralize";

interface MetricsProps {
  stars: number;
  pulls: number;
  issues: number;
}

export function Metrics({ stars, pulls, issues }: MetricsProps) {
  return (
    <Row style={{ gap: 64, alignItems: "flex-start" }}>
      <MetricItem value={stars} label={pluralize('star', stars)} Icon={Star} />
      <MetricItem value={pulls} label={pluralize('pull', pulls)} Icon={Pull} />
      <MetricItem value={issues} label={pluralize('issue', issues)} Icon={Issue} />
    </Row>
  );
}

interface MetricItemProps {
  value: number;
  label: string;
  Icon: IconComponent;
}

function MetricItem({ value, label, Icon }: MetricItemProps) {
  return (
    <Col style={{ gap: 14 }}>
      <Row style={{ gap: 14, alignItems: "center" }}>
        <span style={{ ...TYPOGRAPHY.metricValue, color: COLORS.text }}>
          {value}
        </span>
        <Icon size={40} color={COLORS.icon} />
      </Row>
      <span style={{ ...TYPOGRAPHY.metricLabel, color: COLORS.textLabel }}>
        {label}
      </span>
    </Col>
  );
}
