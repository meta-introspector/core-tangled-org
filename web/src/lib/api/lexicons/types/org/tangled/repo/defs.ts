import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";

const _sourceExternalSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.repo.defs#sourceExternal"),
  ),
  /**
   * git-clone uri of the repo
   */
  uri: /*#__PURE__*/ v.genericUriString(),
});
const _sourceTangledSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.repo.defs#sourceTangled"),
  ),
  /**
   * DID of the repo identity
   */
  did: /*#__PURE__*/ v.didString(),
});

type sourceExternal$schematype = typeof _sourceExternalSchema;
type sourceTangled$schematype = typeof _sourceTangledSchema;

export interface sourceExternalSchema extends sourceExternal$schematype {}
export interface sourceTangledSchema extends sourceTangled$schematype {}

export const sourceExternalSchema =
  _sourceExternalSchema as sourceExternalSchema;
export const sourceTangledSchema = _sourceTangledSchema as sourceTangledSchema;

export interface SourceExternal extends v.InferInput<
  typeof sourceExternalSchema
> {}
export interface SourceTangled extends v.InferInput<
  typeof sourceTangledSchema
> {}
