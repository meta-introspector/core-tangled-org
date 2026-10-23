const SENDER = "noreply@notifs.tangled.org";

interface MailClient {
	name: string;
	url: string;
}

const gmail: MailClient = {
	name: "Gmail",
	url: `https://mail.google.com/mail/u/0/#search/${encodeURIComponent(`from:${SENDER} in:anywhere`)}`
};
const outlook: MailClient = { name: "Outlook", url: "https://outlook.live.com/mail/0/" };
const icloud: MailClient = { name: "iCloud Mail", url: "https://www.icloud.com/mail" };
const proton: MailClient = { name: "Proton Mail", url: "https://mail.proton.me/u/0/inbox" };
const yahoo: MailClient = { name: "Yahoo Mail", url: "https://mail.yahoo.com/" };
const fastmail: MailClient = { name: "Fastmail", url: "https://app.fastmail.com/mail/" };

const BY_DOMAIN: Record<string, MailClient> = {
	"gmail.com": gmail,
	"googlemail.com": gmail,
	"outlook.com": outlook,
	"hotmail.com": outlook,
	"live.com": outlook,
	"msn.com": outlook,
	"icloud.com": icloud,
	"me.com": icloud,
	"mac.com": icloud,
	"proton.me": proton,
	"protonmail.com": proton,
	"pm.me": proton,
	"yahoo.com": yahoo,
	"fastmail.com": fastmail
};

export const mailClientFor = (email: string): MailClient | undefined =>
	BY_DOMAIN[email.trim().toLowerCase().split("@").pop() ?? ""];
