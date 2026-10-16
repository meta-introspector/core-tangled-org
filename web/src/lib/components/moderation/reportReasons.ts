import type { KnownReasonType } from "#lib/api/moderation.ts";
import type { SelectOption } from "#lib/components/ui/selectField.ts";

interface ReportReason extends SelectOption {
	value: KnownReasonType;
}

export const REPORT_REASONS: ReportReason[] = [
	{
		value: "tools.ozone.report.defs#reasonMisleadingSpam",
		label: "Spam",
		group: "Unwanted content"
	},
	{
		value: "tools.ozone.report.defs#reasonMisleadingScam",
		label: "Scam or phishing",
		group: "Unwanted content"
	},
	{
		value: "tools.ozone.report.defs#reasonMisleadingImpersonation",
		label: "Impersonation",
		group: "Unwanted content"
	},
	{
		value: "tools.ozone.report.defs#reasonRuleSiteSecurity",
		label: "Malicious code or security abuse",
		group: "Unwanted content"
	},
	{
		value: "tools.ozone.report.defs#reasonHarassmentTargeted",
		label: "Targeted harassment",
		group: "Abuse"
	},
	{
		value: "tools.ozone.report.defs#reasonHarassmentHateSpeech",
		label: "Hate speech",
		group: "Abuse"
	},
	{
		value: "tools.ozone.report.defs#reasonViolenceThreats",
		label: "Violent threats",
		group: "Abuse"
	},
	{
		value: "tools.ozone.report.defs#reasonSexualUnlabeled",
		label: "Unlabeled sexual content",
		group: "Abuse"
	},
	{
		value: "tools.ozone.report.defs#reasonSelfHarmContent",
		label: "Self-harm",
		group: "Abuse"
	},
	{
		value: "tools.ozone.report.defs#reasonRuleOther",
		label: "Other rule violation",
		group: "Other"
	},
	{ value: "tools.ozone.report.defs#reasonOther", label: "Something else", group: "Other" }
];
