import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _inviteItemSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal(
      "sh.tangled.repo.listCollaboratorInvites#inviteItem",
    ),
  ),
  /**
   * DID that made the offer
   */
  addedBy: /*#__PURE__*/ v.didString(),
  /**
   * When the repository made the offer. This listing sorts and pages on it.
   */
  createdAt: /*#__PURE__*/ v.datetimeString(),
  /**
   * DID the repository offered collaboration to
   */
  subject: /*#__PURE__*/ v.didString(),
});
const _mainSchema = /*#__PURE__*/ v.query(
  "sh.tangled.repo.listCollaboratorInvites",
  {
    params: /*#__PURE__*/ v.object({
      /**
       * Pagination cursor
       */
      cursor: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
      /**
       * @minimum 1
       * @maximum 1000
       * @default 50
       */
      limit: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.integer(), [
          /*#__PURE__*/ v.integerRange(1, 1000),
        ]),
        50,
      ),
      /**
       * Sort direction by createdAt.
       * @default "desc"
       */
      order: /*#__PURE__*/ v.optional(
        /*#__PURE__*/ v.string<"asc" | "desc" | (string & {})>(),
        "desc",
      ),
      /**
       * Repo DID whose outstanding collaboration offers to list.
       */
      subject: /*#__PURE__*/ v.didString(),
    }),
    output: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        cursor: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
        get items() {
          return /*#__PURE__*/ v.array(inviteItemSchema);
        },
      }),
    },
  },
);

type inviteItem$schematype = typeof _inviteItemSchema;
type main$schematype = typeof _mainSchema;

export interface inviteItemSchema extends inviteItem$schematype {}
export interface mainSchema extends main$schematype {}

export const inviteItemSchema = _inviteItemSchema as inviteItemSchema;
export const mainSchema = _mainSchema as mainSchema;

export interface InviteItem extends v.InferInput<typeof inviteItemSchema> {}

export interface $params extends v.InferInput<mainSchema["params"]> {}
export interface $output extends v.InferXRPCBodyInput<mainSchema["output"]> {}

declare module "@atcute/lexicons/ambient" {
  interface XRPCQueries {
    "sh.tangled.repo.listCollaboratorInvites": mainSchema;
  }
}
