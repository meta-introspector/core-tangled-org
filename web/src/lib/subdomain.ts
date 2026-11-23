export const SUBDOMAIN_MIN_LENGTH = 4;
export const SUBDOMAIN_MAX_LENGTH = 63;
export const SUBDOMAIN_PATTERN = /^[a-z0-9]((?:[a-z0-9]|-){2,61}[a-z0-9])?$/;

export const isValidSubdomain = (value: string): boolean =>
	value.length >= SUBDOMAIN_MIN_LENGTH &&
	value.length <= SUBDOMAIN_MAX_LENGTH &&
	SUBDOMAIN_PATTERN.test(value);

export const SUBDOMAIN_RULES = `Lowercase letters, digits, and hyphens; ${SUBDOMAIN_MIN_LENGTH}-${SUBDOMAIN_MAX_LENGTH} characters.`;

export const SUBDOMAIN_TITLE = `Lowercase letters, digits, and hyphens; ${SUBDOMAIN_MIN_LENGTH}-${SUBDOMAIN_MAX_LENGTH} characters; cannot start or end with a hyphen`;

export const subdomainProblem = (value: string, empty: string): string | null => {
	if (!value) return empty;
	if (/[^a-z0-9-]/.test(value)) return "Use only lowercase letters, digits, and hyphens.";
	if (value.startsWith("-") || value.endsWith("-"))
		return "Start and end with a letter or digit.";
	if (value.length < SUBDOMAIN_MIN_LENGTH)
		return `Use at least ${SUBDOMAIN_MIN_LENGTH} characters.`;
	if (!isValidSubdomain(value)) return `Use at most ${SUBDOMAIN_MAX_LENGTH} characters.`;
	return null;
};
