import type { ComponentChildren } from "preact";
import { Col, Row } from "./layout";
import { COLORS, FOOTER_HEIGHT } from "./constants";

export function CardFooter({ children }: { children?: ComponentChildren }) {
  return (
    <Col style={{ height: FOOTER_HEIGHT }}>
      <div
        style={{
          height: 2,
          width: "100%",
          backgroundColor: COLORS.rule,
        }}
      />
      <Row
        style={{
          flexGrow: 1,
          alignItems: "center",
          justifyContent: "space-between",
        }}>
        {children}
      </Row>
    </Col>
  );
}
