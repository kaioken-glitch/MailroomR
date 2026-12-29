# Mailroom 0.7.0 (pre-release)

## Contracts
- Attach a PDF in a company workspace: drop it on Compose or paste its path.
- Signer strip with role, consent, SHA-256 preview and stamp preview.
- The server stamps the last page and records an append-only audit trail.
- Sender and recipient can download the sealed PDF. A **Contract** view lists them.

## Also in this release (0.6.0)
- Compose inside company workspaces, to members who have joined.
- Chat formatting and multi-line messages.
- Resend support.

## Limits
- PDFs up to 5 MB, to one member at a time.
- Contracts arriving by outside email are not detected.
- The stamp is a workspace record, not a legal, government or notary seal.
- Do not use it on an already digitally signed PDF: stamping breaks that signature.

## Upgrading
Redeploy the server first, then install the app.
