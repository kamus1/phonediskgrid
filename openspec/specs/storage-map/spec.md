# storage-map Specification

## Purpose
Shows what takes up the storage of an iPhone as nested coloured squares, like TreeSize does for a disk.
It covers where the data comes from, over the cable or from Apple's report, and how it is added up.

## Requirements

### Requirement: Map of used space
The page SHALL draw the used space as nested squares, sized by the bytes each item takes and coloured by kind,
next to a list with the same data.

#### Scenario: Go into a block
- **WHEN** a block that has contents is clicked
- **THEN** the map and the list show only its contents, and Esc goes back one level

#### Scenario: Biggest files
- **WHEN** the "Biggest" tab is chosen
- **THEN** the list shows up to 100 files of the current block, biggest first, each with where it is

### Requirement: Scan over the cable
The program SHALL read a connected iPhone and show each photo and video, the size of each app and of its data,
iOS, and the rest as one block. iOS does not show more than that over the cable. Data that an app shares with its
extensions, like the chats of WhatsApp, is not in the size that iOS gives, so it is part of the rest.

#### Scenario: Scan
- **WHEN** the iPhone is unlocked, trusts the computer and the scan is started
- **THEN** the blocks add up to the used space that the iPhone reports

#### Scenario: Not ready
- **WHEN** the cable, the permission or the USB service of Apple is missing, or the screen is locked
- **THEN** the page says which one and what to do, and the scan cannot be started

#### Scenario: Cable pulled out
- **WHEN** the connection is lost in the middle of a scan
- **THEN** the scan ends with an error that says to check the cable, instead of waiting forever

### Requirement: Space counted once
Both modes SHALL leave out the copies that iCloud sync keeps in `PhotoData/CPL` when they are the same size in bytes as a
photo in the camera roll. They share their space with the photo: a real report adds up to the used space only without them.

#### Scenario: Copy of a photo
- **WHEN** a video of 8 GB in the camera roll also has a copy for iCloud
- **THEN** 8 GB are added, not 16, and the page says how much was left out

#### Scenario: File listed under two names
- **WHEN** a report lists two paths with the same inode in the same volume
- **THEN** its space is added once

#### Scenario: Total of a report
- **WHEN** a report from iOS 27 is opened
- **THEN** the used and free space are the ones the report gives, and what its files do not explain is shown as "No detail"

### Requirement: Full report from Apple
The page SHALL read Apple's "Disk Space Diagnostics" report (FilesystemMeta) and show every file in it, with those of
System Data. The column of the path is detected, because it is not the same in iOS 18 and iOS 27.

#### Scenario: Report dragged in
- **WHEN** a report is dropped on the page
- **THEN** the map shows apps by name, photos, System Data and iOS

#### Scenario: Report still on the iPhone
- **WHEN** the program is open and the connected iPhone has a report
- **THEN** it can be opened from the page without copying it by hand

#### Scenario: Another file
- **WHEN** the file is not a report, or it is cut short
- **THEN** the page says so and shows no map

### Requirement: Page alone or with the program
The page SHALL work on its own, opened as a file and with nothing installed, for Apple's report. The program SHALL add
the cable to that same page on Linux, Windows and Mac, because a browser cannot talk to an iPhone reliably.

#### Scenario: Page alone
- **WHEN** `web/index.html` is opened without the program
- **THEN** a report can be opened, and nothing about the cable is shown

### Requirement: Data stays on the computer
The page and the program SHALL NOT send anything read from the iPhone outside the computer.

#### Scenario: Another site asks the program
- **WHEN** a request comes without the key of the session or for another host
- **THEN** the answer is 403 and has no data from the iPhone
