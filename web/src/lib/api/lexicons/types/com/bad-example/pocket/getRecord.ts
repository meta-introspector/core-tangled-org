import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _mainSchema = /*#__PURE__*/ v.query("com.bad-example.pocket.getRecord", {
  params: /*#__PURE__*/ v.object({
    collection: /*#__PURE__*/ v.nsidString(),
    /**
     * actor to read from, defaults to the caller
     */
    repo: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
    rkey: /*#__PURE__*/ v.recordKeyString(),
  }),
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      value: /*#__PURE__*/ v.unknown(),
    }),
  },
});

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "com.bad-example.pocket.getRecord": mainSchema;
  }
}
