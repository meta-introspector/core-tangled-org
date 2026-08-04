import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as ShTangledPullDefs from "./defs.js";

const _mainSchema = /*#__PURE__*/ v.query("sh.tangled.pull.getPullView", {
  params: /*#__PURE__*/ v.object({
    uri: /*#__PURE__*/ v.resourceUriString(),
  }),
  output: {
    type: "lex",
    get schema() {
      return ShTangledPullDefs.pullViewDetailedSchema;
    },
  },
});

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params extends v.InferInput<mainSchema["params"]> {}
export type $output = v.InferXRPCBodyInput<mainSchema["output"]>;

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "sh.tangled.pull.getPullView": mainSchema;
  }
}
