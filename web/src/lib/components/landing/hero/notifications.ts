/** One side of a notification: who or what, with an avatar when there is one. */
export interface Party {
	name: string;
	/** Profile, repository or pull request page. */
	href: string;
	avatar?: string;
	/** Shown in the avatar's place when it can't be loaded (someone without a face). */
	initial?: string;
	/** A logo rather than a photo — drawn larger in its ring. */
	logo?: boolean;
}

export interface Notification {
	actor: Party;
	verb: string;
	subject: Party;
	/** When it happened (ISO 8601): the card says how long ago. */
	at?: string;
}
