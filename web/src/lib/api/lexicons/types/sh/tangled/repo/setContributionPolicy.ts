import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _mainSchema = /*#__PURE__*/ v.procedure(
  "sh.tangled.repo.setContributionPolicy",
  {
    params: null,
    input: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        /**
         * anyone: any account with a DID can contribute. Members: accounts on this knot's member grant list. Collaborators: the owner and the repository's collaborators.
         */
        contributionPolicy: /*#__PURE__*/ v.literalEnum([
          "anyone",
          "collaborators",
          "members",
        ]),
        /**
         * DID of the repository this policy change is for
         */
        repo: /*#__PURE__*/ v.didString(),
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
    "sh.tangled.repo.setContributionPolicy": mainSchema;
  }
}
