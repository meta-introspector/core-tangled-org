import type { AtprotoAudience, Did } from "@atcute/lexicons/syntax";

export const DEFAULT_POCKET_DID: Did = "did:web:tangled.org";

export const serviceNames = {
	bobbin: "tangled_bobbin",
	deliberi: "tangled_deliberi",
	migrator: "tangled_migrator",
	pocket: "tangled_pocket",
	sites: "tangled_sites",
	moderation: "atproto_labeler"
} as const;

export type FixedService = keyof typeof serviceNames;

export const serviceAudience = (service: FixedService, did: Did): AtprotoAudience => {
	if (!did.startsWith("did:web:") && !did.startsWith("did:plc:"))
		throw new Error(`Unsupported service DID: ${did}`);
	return `${did}#${serviceNames[service]}` as AtprotoAudience;
};

// held back from atproto-proxy and aud=* scopes because they read or change private notices
export const privateNotificationMethods: ReadonlySet<string> = new Set([
	"org.tangled.temp.notification.getUnreadCount",
	"org.tangled.temp.notification.listNotifications",
	"org.tangled.temp.notification.markAllRead",
	"org.tangled.temp.notification.markEntityRead",
	"org.tangled.temp.notification.updateSeen"
]);

export const rpcServices: Readonly<Partial<Record<string, FixedService>>> = {
	"com.atproto.moderation.createReport": "moderation",
	"com.bad-example.pocket.getPreferences": "pocket",
	"com.bad-example.pocket.putPreferences": "pocket",
	"com.bad-example.pocket.getRecord": "pocket",
	"com.bad-example.pocket.putRecord": "pocket",
	"com.bad-example.pocket.deleteRecord": "pocket",
	"org.tangled.temp.account.addEmail": "deliberi",
	"org.tangled.temp.account.deleteEmail": "deliberi",
	"org.tangled.temp.account.dismissNewsletter": "deliberi",
	"org.tangled.temp.account.getNewsletterPreference": "deliberi",
	"org.tangled.temp.account.listEmails": "deliberi",
	"org.tangled.temp.account.setPrimaryEmail": "deliberi",
	"org.tangled.temp.account.subscribeNewsletter": "deliberi",
	"org.tangled.temp.notification.getPreferences": "deliberi",
	"org.tangled.temp.notification.getUnreadCount": "deliberi",
	"org.tangled.temp.notification.listNotifications": "deliberi",
	"org.tangled.temp.notification.markAllRead": "deliberi",
	"org.tangled.temp.notification.markEntityRead": "deliberi",
	"org.tangled.temp.notification.updatePreferences": "deliberi",
	"org.tangled.temp.notification.updateSeen": "deliberi",
	"org.tangled.temp.migrator.createTask": "migrator",
	"org.tangled.temp.migrator.describeSource": "migrator",
	"org.tangled.temp.migrator.getTask": "migrator",
	"org.tangled.temp.migrator.listTasks": "migrator",
	"org.tangled.temp.migrator.retryJob": "migrator",
	"org.tangled.temp.site.claimDomain": "sites",
	"org.tangled.temp.site.getDomainClaim": "sites",
	"org.tangled.temp.site.releaseDomain": "sites",
	"org.tangled.temp.repo.disableSite": "sites",
	"org.tangled.temp.repo.deploySite": "sites",
	"org.tangled.temp.repo.getDeployHistory": "sites",
	"org.tangled.temp.repo.getSiteConfig": "sites",
	"org.tangled.temp.repo.updateSiteConfig": "sites",
	"org.tangled.temp.search.searchCode": "bobbin",
	"org.tangled.feed.getTimeline": "bobbin",
	"org.tangled.foster.unmarkLiarAccount": "bobbin",
	"org.tangled.graph.listNetworkVouches": "bobbin"
};
