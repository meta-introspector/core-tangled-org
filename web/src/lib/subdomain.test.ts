import { describe, expect, it } from "vitest";
import {
	isValidSubdomain,
	SUBDOMAIN_MAX_LENGTH,
	SUBDOMAIN_MIN_LENGTH,
	SUBDOMAIN_PATTERN,
	subdomainProblem
} from "#lib/subdomain.ts";

describe("isValidSubdomain", () => {
	it.each(["team", "team-123", "a".repeat(SUBDOMAIN_MAX_LENGTH)])("accepts %j", (value) => {
		expect(isValidSubdomain(value)).toBe(true);
	});

	it.each([
		"a".repeat(SUBDOMAIN_MIN_LENGTH - 1),
		"a".repeat(SUBDOMAIN_MAX_LENGTH + 1),
		"-team",
		"team-",
		"Team",
		"team_name"
	])("rejects %j", (value) => {
		expect(isValidSubdomain(value)).toBe(false);
	});
});

describe("subdomainProblem", () => {
	it.each([
		["", "Choose one."],
		["Team", "Use only lowercase letters, digits, and hyphens."],
		["team_name", "Use only lowercase letters, digits, and hyphens."],
		["-team", "Start and end with a letter or digit."],
		["team-", "Start and end with a letter or digit."],
		["abc", `Use at least ${SUBDOMAIN_MIN_LENGTH} characters.`],
		["a".repeat(SUBDOMAIN_MAX_LENGTH + 1), `Use at most ${SUBDOMAIN_MAX_LENGTH} characters.`],
		["team-123", null]
	])("explains %j", (value, problem) => {
		expect(subdomainProblem(value, "Choose one.")).toBe(problem);
	});
});

describe("SUBDOMAIN_PATTERN", () => {
	// browsers compile a pattern attribute with the v flag
	const attribute = new RegExp(`^(?:${SUBDOMAIN_PATTERN.source})$`, "v");

	it.each(["team", "team-123", "a--b", "-team", "team-", "Team", "team_name"])(
		"agrees with isValidSubdomain on %j as a pattern attribute",
		(value) => {
			expect(attribute.test(value)).toBe(isValidSubdomain(value));
		}
	);
});
