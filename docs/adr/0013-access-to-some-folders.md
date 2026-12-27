# ADR 0013: Access to Some Folders of a Library

- Status: Accepted
- Date: 2026-12-27
- Replaces the consequence in ADR 0011 that access is to a whole library

## Decision

**A membership covers the whole library, or only some folders.** The role
(member or viewer) says what someone may do; the folders say where. The owner
chooses both, for a member or in an invitation, so nobody sees everything first
and less later.

**Folders are kept by id**, in `member_folders`. Access follows a folder that is
moved or renamed in HomeCloud. Whether it is the whole library is a column of its
own, `whole_library`, and not "has no folders listed": someone whose only folder
is deleted sees nothing, not everything.

**One rule for a path.** It is in one of the folders, or on the way to one, or it
does not exist. Folders on the way are listed with only what leads onward, in the
web app and on the network drive alike, so their names are visible. The dialog
where folders are chosen says so.

**What is in a folder is theirs to change; the folder is not.** A member can add,
move, trash, restore and share inside their folders. Renaming, moving or deleting
the folder itself is for people who can see the whole library, and nothing can be
moved out to where they cannot see.

**What belongs to the library needs all of it.** Albums, televisions, hidden
memories, scans and phone backup are refused. Albums are still shown, with only the
pictures they can see, and left out when there are none.

**Seeing less ends what they set up.** Taking a folder away revokes their links,
upload links and televisions and drops unfinished uploads, as becoming a viewer
does. Giving more changes nothing else.

## How it is enforced

- `authorize` returns an `Access`, which the compiler does not let a handler
  ignore. It passes the `reach` on, asks for the whole library, or says its
  answer tells nothing.
- Every query that lists items takes a `Reach`. There is no version without.
- One item is checked by climbing the folders it is in. Items in the trash keep
  the path they had, which may since belong to another folder, so a path is not
  trusted there.
- `tests/folder_access.rs` reads the route table. It calls every GET route as
  someone with one folder and fails if anything outside is mentioned, and tries
  every changing route on things outside.

## Measured

1.2 million pictures in 1,500 folders, PostgreSQL 16, the first page of the
timeline: 0.4 ms for someone with the whole library, as before. For someone with
one folder of 800 pictures, 199 ms: the timeline index is read to the end by three
workers. An index on paths brought that to 7 ms, for 67 MB and a cost on every
write. Left out until someone needs it.

## Consequences

- A folder renamed on the disk without HomeCloud is a new folder to it, so
  access to it ends until the owner chooses it again.
- A folder in the trash gives no access, and gives it again when restored.
- A television always shows the whole library.
