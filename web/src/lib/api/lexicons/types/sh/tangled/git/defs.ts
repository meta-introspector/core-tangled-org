import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";

const _signatureSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.git.defs#signature"),
  ),
  /**
   * Person email
   */
  email: /*#__PURE__*/ v.string(),
  /**
   * Person name
   */
  name: /*#__PURE__*/ v.string(),
  /**
   * Timestamp of the signature
   */
  when: /*#__PURE__*/ v.datetimeString(),
});

type signature$schematype = typeof _signatureSchema;

export interface signatureSchema extends signature$schematype {}

export const signatureSchema = _signatureSchema as signatureSchema;

export interface Signature extends v.InferInput<typeof signatureSchema> {}
