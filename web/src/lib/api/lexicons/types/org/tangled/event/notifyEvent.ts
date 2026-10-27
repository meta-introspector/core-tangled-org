import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as OrgTangledCiTriggerManual from "../ci/trigger/manual.js";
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
          OrgTangledCiTriggerManual.mainSchema,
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
       * Text returned by the server for this push, like how to follow a started CI.
       * @maxLength 1000
       */
      message: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
          /*#__PURE__*/ v.stringLength(0, 1000),
        ]),
      ),
      /**
       * Spindle-local id of the scheduled pipeline
       */
      pipeline: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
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
