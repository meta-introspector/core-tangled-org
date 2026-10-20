import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as OrgTangledEventPullRequest from "./pullRequest.js";
import * as OrgTangledEventPush from "./push.js";

const _mainSchema = /*#__PURE__*/ v.procedure("org.tangled.event.notifyEvent", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Tangled event object
       */
      get event() {
        return /*#__PURE__*/ v.variant([
          OrgTangledEventPullRequest.mainSchema,
          OrgTangledEventPush.mainSchema,
        ]);
      },
      /**
       * Repository DID
       */
      repo: /*#__PURE__*/ v.didString(),
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * AT-URI of the scheduled pipeline
       */
      pipeline: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.resourceUriString()),
    }),
  },
});

type main$schematype = typeof _mainSchema;

export interface mainSchema extends main$schematype {}

export const mainSchema = _mainSchema as mainSchema;

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "org.tangled.event.notifyEvent": mainSchema;
  }
}
