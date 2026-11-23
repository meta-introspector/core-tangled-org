<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { resolve } from "$app/paths";
	import LegalPage, { type LegalSection } from "#lib/components/landing/legal/LegalPage.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";

	const CONTACT = "team@tangled.org";

	const PROCESSORS = [
		{
			name: "Cloudflare",
			location: "Global, US company",
			purpose:
				"Hosting the web app and API, content delivery, storage (including the mapping between your email address and your account), the captcha shown when you sign up (Turnstile) and the image proxy",
			data: "IP addresses, request data, email address and account identifier, content served through the Service"
		},
		{
			name: "Google Cloud",
			location: "EU (Finland)",
			purpose: "Hosting the indexer and backend services that power search and timelines",
			data: "Public AT Protocol records, request data"
		},
		{
			name: "Resend",
			location: "US",
			purpose: "Sending account and notification emails, and the newsletter",
			data: "Email address, email content"
		},
		{
			name: "PostHog",
			location: "EU",
			purpose: "Product analytics",
			data: "Account identifier (DID) and actions such as creating repositories, starring or following"
		},
		{
			name: "GitHub",
			location: "US",
			purpose:
				"Importing repositories, SSH keys and email addresses, only if you connect GitHub",
			data: "Your GitHub access token and the data you choose to import"
		}
	];

	const SECTIONS: LegalSection[] = [
		{ id: "atproto", title: "How Tangled Handles Data", body: atproto },
		{ id: "collect", title: "Information We Collect", body: collect },
		{ id: "use", title: "How We Use Your Information", body: use },
		{ id: "processors", title: "Service Providers", body: processors },
		{ id: "sharing", title: "Other Sharing", body: sharing },
		{ id: "location", title: "Where Data Is Stored", body: location },
		{ id: "retention", title: "Data Retention", body: retention },
		{ id: "security", title: "Data Security", body: security },
		{ id: "rights", title: "Your Rights", body: rights },
		{ id: "cookies", title: "Cookies", body: cookies },
		{ id: "children", title: "Children", body: children },
		{ id: "changes", title: "Changes to This Policy", body: changes },
		{ id: "contact", title: "Contact", body: contact }
	];
</script>

<Meta
	title="Privacy Policy · Tangled"
	description="How Tangled Labs Oy collects, uses and shares personal data when you use Tangled."
	canonical="https://tangled.org/privacy"
/>

{#snippet intro()}
	<p>
		This Privacy Policy describes how Tangled Labs Oy (“Tangled”, “we”, “us” or “our”), based in
		Helsinki, Finland, collects, uses and shares personal data when you use the Tangled platform
		and the services we run for it (the “Service”). We are the controller of the personal data
		described here.
	</p>
{/snippet}

{#snippet atproto()}
	<p>
		Tangled is built on the AT Protocol, an open network where much of your data is public by
		design. Your profile, repositories you make public, issues, pull requests, comments, stars
		and follows are published as records that anyone on the network can read, including other
		services that are not run by us.
	</p>
	<p>
		Your account is hosted on a Personal Data Server (PDS). If we host your account (a tngl.sh
		handle), we are responsible for that data. If your account is hosted by another provider,
		such as Bluesky or your own server, that provider's privacy policy governs the data it
		stores. The same applies to knots and spindles you run yourself.
	</p>
{/snippet}

{#snippet collect()}
	<h3>Information you give us</h3>
	<ul>
		<li>Your handle, email address and password, if we host your account</li>
		<li>Email addresses you add for notifications and commit attribution</li>
		<li>Profile information, SSH and signing keys you choose to add</li>
		<li>Repositories, issues, pull requests, comments and other content you publish</li>
		<li>CI workflows you run on our spindles, and their logs</li>
		<li>Your email address, if you sign up for the newsletter</li>
		<li>Data you import from GitHub, if you connect your GitHub account</li>
	</ul>
	<h3>Information collected automatically</h3>
	<ul>
		<li>IP addresses, browser and device information, and request logs</li>
		<li>Information about how you use the Service, such as the actions you take</li>
	</ul>
{/snippet}

{#snippet use()}
	<p>We use your information to:</p>
	<ul>
		<li>Provide, maintain and secure the Service (to perform our contract with you)</li>
		<li>Send you account emails and the notifications you have turned on</li>
		<li>Prevent spam, abuse and fraud (our legitimate interest)</li>
		<li>Understand how the Service is used so we can improve it (our legitimate interest)</li>
		<li>Send you the newsletter, if you subscribed (your consent)</li>
		<li>Comply with legal obligations</li>
	</ul>
	<p>We do not sell your personal data, and we do not use it for advertising.</p>
{/snippet}

{#snippet processors()}
	<p>
		We use the following service providers to run the Service. They process personal data on our
		behalf and under our instructions:
	</p>
	<table>
		<thead>
			<tr>
				<th scope="col">Provider</th>
				<th scope="col">Purpose</th>
				<th scope="col">Data</th>
			</tr>
		</thead>
		<tbody>
			{#each PROCESSORS as processor (processor.name)}
				<tr>
					<td><strong>{processor.name}</strong><br />{processor.location}</td>
					<td>{processor.purpose}</td>
					<td>{processor.data}</td>
				</tr>
			{/each}
		</tbody>
	</table>
{/snippet}

{#snippet sharing()}
	<p>Beyond the providers above, we share data only:</p>
	<ul>
		<li>
			With the AT Protocol network, as part of how it works: for example, your handle is
			resolved through public directory services such as plc.directory and Bluesky's public
			API when you sign in
		</li>
		<li>
			With search engines, by notifying them of new or deleted public pages, such as your
			profile and public repositories
		</li>
		<li>When required by law or legal process</li>
		<li>To protect the rights, property or safety of Tangled, our users or the public</li>
		<li>
			In connection with a merger, acquisition or sale of assets, subject to appropriate
			protections
		</li>
	</ul>
{/snippet}

{#snippet location()}
	<p>
		Our core services run in the European Union. Some of our providers are located in, or may
		process data in, other countries, including the United States. Where personal data is
		transferred outside the European Economic Area, we rely on appropriate safeguards, such as
		the European Commission's Standard Contractual Clauses or the EU-US Data Privacy Framework.
	</p>
{/snippet}

{#snippet retention()}
	<p>
		We keep personal data for as long as your account is active, or as long as we need it to
		provide the Service, and longer only where the law requires it. When you delete your
		account, we delete the data we hold about you, except where we must keep it for legal
		reasons.
	</p>
	<p>
		If you connect GitHub to import repositories, we delete your stored GitHub credentials
		within an hour. Records you have published to the AT Protocol network may already have been
		copied by other services, which we cannot delete.
	</p>
{/snippet}

{#snippet security()}
	<p>
		We use appropriate technical and organizational measures to protect personal data against
		unauthorized access, alteration, disclosure or destruction. No method of transmission or
		storage is completely secure. To report a security issue, contact
		<a href="mailto:security@tangled.org">security@tangled.org</a>.
	</p>
{/snippet}

{#snippet rights()}
	<p>Under the GDPR and other applicable laws, you have the right to:</p>
	<ul>
		<li>Access the personal data we hold about you</li>
		<li>Correct inaccurate data</li>
		<li>Have your data deleted</li>
		<li>Restrict or object to processing</li>
		<li>Receive your data in a portable format</li>
		<li>Withdraw consent at any time, where processing is based on consent</li>
	</ul>
	<p>
		To exercise these rights, contact us at <a href="mailto:{CONTACT}">{CONTACT}</a>. You also
		have the right to lodge a complaint with a supervisory authority; in Finland, this is the
		Data Protection Ombudsman (<a href="https://tietosuoja.fi/en">tietosuoja.fi</a>).
	</p>
{/snippet}

{#snippet cookies()}
	<p>
		We use cookies that are necessary for the Service to work, such as keeping you signed in and
		remembering which account you are using. We do not use advertising cookies. When you sign
		up, we use Cloudflare Turnstile to prevent spam, which may process information about your
		browser.
	</p>
{/snippet}

{#snippet children()}
	<p>
		The Service is not intended for children under 16. We do not knowingly collect personal data
		from children under 16, and if we learn that we have, we will delete it.
	</p>
{/snippet}

{#snippet changes()}
	<p>
		We may update this Privacy Policy from time to time. We will post the updated policy on this
		page and update the date above, and for significant changes we will let you know in advance.
	</p>
{/snippet}

{#snippet contact()}
	<p>
		If you have questions about this Privacy Policy or how we handle your data, contact us at
		<a href="mailto:{CONTACT}">{CONTACT}</a>. See also our
		<a href={resolve("/terms")}>Terms of Service</a>.
	</p>
{/snippet}

<LegalPage
	title="Privacy Policy"
	subtitle="What we collect, and why."
	updated="October 23, 2026"
	{intro}
	sections={SECTIONS}
/>
