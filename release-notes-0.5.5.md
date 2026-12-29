# Mailroom 0.5.5 (pre-release)

A layout update with a new Sent page, a reorganised sidebar and a clearer New chat screen.

## Highlights

### New Sent page
- Full-width list with avatar, recipient, subject, preview and time.
- Point at a message to **star**, **archive** or **trash** it.
- Click the tag icon to cycle through labels.
- Open a message to read it, then use **Back** to return.

### New sidebar
| Section | Contents |
|---|---|
| Main | Compose, Inbox, Starred, Snoozed, Sent, Drafts, Archive |
| Labels | Design review, Launch, Research, Hiring |
| Team | Chat & groups, plus team folders and Members in company workspaces |
| More | All mail, Trash |

### New chat or group
- Centred form with labelled fields.
- Pick colleagues who have joined, or type addresses.
- Broadcast groups are explained on the screen.
- An empty list now says "No chats yet".

## Also changed
- Sidebar hover is fainter, so it is easy to tell apart from the selected item.
- Gmail business workspaces no longer show Mail, Compose, Sent or Drafts, because sending is not supported there yet.

## Upgrading
1. Update the **server** first. The colleague list and hidden mail items depend on it.
2. Close Mailroom.
3. Run `Mailroom-Setup-0.5.5.exe`.

## Known limitations
- Stars, archive, trash and labels are lost when the app closes.
- Drafts holds one unsent message.
- No drag and drop between folders.
- Personal workspaces show no colleague list.
- The invited-user flow is not yet confirmed.
