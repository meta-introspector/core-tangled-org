import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as ComBadExamplePocketDefs from "./defs.js";

const _mainSchema = /*#__PURE__*/ v.procedure(
  "com.bad-example.pocket.putPreferences",
  {
    params: null,
    input: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        get preferences() {
          return ComBadExamplePocketDefs.preferencesSchema;
        },
        /**
         * write only if the stored rev is still this one, or only if nothing is stored yet when null. absent means a blind write
         */
        swapRev: /*#__PURE__*/ v.optional(
          /*#__PURE__*/ v.nullable(/*#__PURE__*/ v.string()),
        ),
      }),
    },
    output: null,
  },
);

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "com.bad-example.pocket.putPreferences": mainSchema;
  }
}
