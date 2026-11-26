import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";
import * as OrgTangledRepoDefs from "./defs.js";

const _mainSchema = /*#__PURE__*/ v.procedure("org.tangled.repo.createRepo", {
  params: null,
  input: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      createdAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
      /**
       * Default branch of the repository.
       */
      defaultBranch: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      /**
       * @minGraphemes 1
       * @maxGraphemes 140
       */
      description: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
          /*#__PURE__*/ v.stringGraphemes(1, 140),
        ]),
      ),
      /**
       * Optional user-provided DID to use as the repo identity instead of minting one.
       */
      did: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
      /**
       * Name of the repository.
       */
      name: /*#__PURE__*/ v.recordKeyString(),
      /**
       * Only the owner and collaborators can see a private repository. Can be made public later, not private again.
       * @default false
       */
      private: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.boolean(), false),
      /**
       * Retry a failed or partial #sourceLink import into an existing private repository with a new link. Never creates a repository.
       */
      retryImport: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.boolean()),
      /**
       * A source to clone from, populate this when forking or importing a repository.
       */
      get source() {
        return /*#__PURE__*/ v.optional(
          /*#__PURE__*/ v.variant([
            sourceLinkSchema,
            OrgTangledRepoDefs.sourceExternalSchema,
            OrgTangledRepoDefs.sourceTangledSchema,
          ]),
        );
      },
      spindle: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
      /**
       * Topics related to the repo
       * @maxLength 50
       */
      topics: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.constrain(
          /*#__PURE__*/ v.array(
            /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
              /*#__PURE__*/ v.stringLength(0, 50),
            ]),
          ),
          [/*#__PURE__*/ v.arrayLength(0, 50)],
        ),
      ),
      /**
       * Any URI related to the repo
       */
      website: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.genericUriString()),
    }),
  },
  output: {
    type: "lex",
    schema: /*#__PURE__*/ v.object({
      did: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
      /**
       * Multibase-encoded public signing key the knot holds for this repository
       */
      key: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
    }),
  },
});
const _sourceLinkSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.repo.createRepo#sourceLink"),
  ),
  uri: /*#__PURE__*/ v.genericUriString(),
});

type main$schematype = typeof _mainSchema;
type sourceLink$schematype = typeof _sourceLinkSchema;

export interface mainSchema extends main$schematype {}
export interface sourceLinkSchema extends sourceLink$schematype {}

export const mainSchema = _mainSchema as mainSchema;
export const sourceLinkSchema = _sourceLinkSchema as sourceLinkSchema;

export interface SourceLink extends v.InferInput<typeof sourceLinkSchema> {}

export interface $params {}
export interface $input extends v.InferXRPCBodyInput<mainSchema["input"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCProcedures {
    "org.tangled.repo.createRepo": mainSchema;
  }
}
