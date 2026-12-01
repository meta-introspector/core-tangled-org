deliberi is the off-protocol data server. It handles notifications fan-out and
their preferences, and email delivery.

For private repo notices, `DELIBERI_NOTIFY_ENDPOINT` defaults to
`https://$DELIBERI_HOSTNAME`. Set it to a separate HTTPS base URL for each
instance sharing a service DID.
