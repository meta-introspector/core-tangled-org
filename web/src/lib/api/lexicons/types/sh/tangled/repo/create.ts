import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _mainSchema = /*#__PURE__*/ v.procedure("sh.tangled.repo.create", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Default branch to push to
       */
      defaultBranch: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      /**
       * Name of the repository
       */
      name: /*#__PURE__*/ v.string(),
      /**
       * Optional user-provided did:web to use as the repo identity instead of minting a did:plc.
       */
      repoDid: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
      /**
       * Rkey of the repository record
       */
      rkey: /*#__PURE__*/ v.recordKeyString(),
      /**
       * A source to clone from, populate this when forking or importing a repository.
       */
      get source() {
        return /*#__PURE__*/ v.optional(sourceSchema);
      },
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      /**
       * Multibase-encoded public signing key the knot holds for this repository
       */
      key: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      repoDid: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
    }),
  },
});
const _sourceSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.repo.create#source"),
  ),
  /**
   * fork tracks the source as upstream; import is a one-time copy.
   */
  kind: /*#__PURE__*/ v.string<"fork" | "import" | (string & {})>(),
  /**
   * Git URL to clone from
   */
  url: /*#__PURE__*/ v.genericUriString(),
});

type main$schematype = typeof _mainSchema;
type source$schematype = typeof _sourceSchema;

export interface mainSchema extends main$schematype {}
export interface sourceSchema extends source$schematype {}

export const mainSchema = _mainSchema as mainSchema;
export const sourceSchema = _sourceSchema as sourceSchema;

export interface Source extends v.InferInput<typeof sourceSchema> {}

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "sh.tangled.repo.create": mainSchema;
  }
}
