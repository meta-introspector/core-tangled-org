import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import type {} from "@atcute/lexicons/ambient";

const _inviteItemSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("sh.tangled.knot.listMemberInvitesBy#inviteItem"),
  ),
  /**
   * DID that made the offer.
   */
  addedBy: /*#__PURE__*/ v.didString(),
  /**
   * When the knot made the offer. This listing sorts on it by newest first.
   */
  createdAt: /*#__PURE__*/ v.datetimeString(),
  /**
   * did:web of knot that made this offer. Check against pending.
   */
  knot: /*#__PURE__*/ v.didString(),
  /**
   * Invite record on knot's repo.
   */
  uri: /*#__PURE__*/ v.resourceUriString(),
});
const _mainSchema = /*#__PURE__*/ v.query(
  "sh.tangled.knot.listMemberInvitesBy",
  {
    params: /*#__PURE__*/ v.object({
      /**
       * Actor DID offered membership.
       */
      subject: /*#__PURE__*/ v.didString(),
    }),
    output: {
      type: "lex",
      schema: /*#__PURE__*/ v.object({
        get items() {
          return /*#__PURE__*/ v.array(inviteItemSchema);
        },
        /**
         * The knots that this indexation hasn't yet read.
         */
        pending: /*#__PURE__*/ v.array(/*#__PURE__*/ v.didString()),
        /**
         * Per-subject cut dropped offers from items. If truncated is true, missing offers won't advertise that they were withdrawn, same as with pending knots.
         */
        truncated: /*#__PURE__*/ v.boolean(),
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
    "sh.tangled.knot.listMemberInvitesBy": mainSchema;
  }
}
