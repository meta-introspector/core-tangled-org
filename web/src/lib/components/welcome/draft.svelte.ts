// the step panes are destroyed and created again on each transition, so the state
// cannot live inside them. the appview has the same split, for a different reason: it
// keeps progress in the `onboarding` table and the profile and keys on the record.
// because of this, when this module connects to real storage later, the change will
// replace the module, not move the state into the components.

import { initialKeys, newKey, type MockKey } from "./mock";

export const draft = $state({
	description: "",
	pronouns: "",
	website: "",
	/** a local object url until there is an upload endpoint to post to */
	// SAFETY: starts empty, and the picture step fills it with an object url.
	picture: undefined as string | undefined,
	keys: [...initialKeys] satisfies MockKey[]
});

/** the appview activates the Next button and shows it in green, after any profile
 *  field has text in it */
export const profileFilled = () =>
	[draft.description, draft.pronouns, draft.website].some((value) => value.trim() !== "");

// the counter is in this module, not in KeysStep, because the pane is created again
// on every transition. a counter local to the component would restart and collide
// with the ids already in the list
let nextKeyId = 1;

export const addKey = (name: string, key: string) => {
	draft.keys = [...draft.keys, newKey(nextKeyId++, name, key)];
};

export const removeKey = (id: number) => {
	draft.keys = draft.keys.filter((key) => key.id !== id);
};
