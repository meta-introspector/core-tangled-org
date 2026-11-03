import { describe, expect, it } from "vitest";
import { INVALID_HANDLE, profileIdentifier } from "#lib/api/profileIdentifier.ts";

const DID = "did:plc:epbi6paber3mxm7237xkwvj5";

describe("profileIdentifier", () => {
	it("uses a valid handle", () => {
		expect(profileIdentifier("opensocial.group", DID)).toBe("opensocial.group");
	});

	it.each([INVALID_HANDLE, "", undefined])("falls back to the did for %j", (handle) => {
		expect(profileIdentifier(handle, DID)).toBe(DID);
	});
});
