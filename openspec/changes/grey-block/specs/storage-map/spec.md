## MODIFIED Requirements

### Requirement: Scan over the cable
The program SHALL read a connected iPhone and show each photo and video, the size of each app and of its data,
iOS, and the rest as one block. iOS does not show more than that over the cable. Data that an app shares with its
extensions, like the chats of WhatsApp, is not in the size that iOS gives, so it is part of the rest. The name of
that block SHALL say so when WhatsApp is installed, and the block SHALL have a button that leads to the full report.

#### Scenario: Scan
- **WHEN** an iPhone that is unlocked and trusts the computer is plugged in
- **THEN** the scan starts by itself, and the blocks add up to the used space that the iPhone reports

#### Scenario: Not ready
- **WHEN** the cable, the permission or the USB service of Apple is missing, or the screen is locked
- **THEN** the window says which one and what to do, and goes on by itself once it is solved

#### Scenario: Cable pulled out
- **WHEN** the connection is lost in the middle of a scan
- **THEN** the scan ends with an error that says to check the cable, instead of waiting forever

#### Scenario: A big grey block
- **WHEN** most of the used space is in the block that iOS does not show
- **THEN** its name says what is usually in it, and its button opens a report or tells how to make one, without promising
  how long it takes
