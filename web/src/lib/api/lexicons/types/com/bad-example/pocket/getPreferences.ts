import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as ComBadExamplePocketDefs from "./defs.js";

const _mainSchema = /*#__PURE__*/ v.query(
  "com.bad-example.pocket.getPreferences",
  {
    params: /*#__PURE__*/ v.object({}),
    output: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        get preferences() {
          return ComBadExamplePocketDefs.preferencesSchema;
        },
        /**
         * opaque revision of the stored preferences, pass as swapRev. pockets without compare-and-swap leave it out
         */
        rev: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      }),
    },
  },
);

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "com.bad-example.pocket.getPreferences": mainSchema;
  }
}
