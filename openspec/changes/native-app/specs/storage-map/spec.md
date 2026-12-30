## ADDED Requirements

### Requirement: One file to open
The program SHALL be one executable each for Windows, Mac and Linux that opens its own window with a double click,
without a browser, a terminal or anything else of ours to install.

#### Scenario: Open
- **WHEN** the executable is opened
- **THEN** its window appears, and closing that window ends the program

#### Scenario: Apple's USB service is missing
- **WHEN** the computer does not have the service that talks to the iPhone
- **THEN** the window says what to install, and a report can still be opened

### Requirement: Nothing leaves the computer
The program SHALL NOT send anything read from the iPhone outside the computer.

#### Scenario: No network
- **WHEN** the computer has no internet
- **THEN** scanning and opening a report work the same

## MODIFIED Requirements

### Requirement: Map of used space
The window SHALL draw the used space as nested squares, sized by the bytes each item takes and coloured by kind,
next to a list with the same data, in light and dark.

#### Scenario: Go into a block
- **WHEN** a block that has contents is clicked
- **THEN** the map zooms into it and the list shows only its contents, and Esc goes back one level

#### Scenario: Biggest files
- **WHEN** the "Biggest files" tab is chosen
- **THEN** the list shows the biggest files of the current block, biggest first, each with what it belongs to

### Requirement: Scan over the cable
The program SHALL read a connected iPhone and show each photo and video, the size of each app and of its data,
iOS, and the rest as one block. iOS does not show more than that over the cable. Data that an app shares with its
extensions, like the chats of WhatsApp, is not in the size that iOS gives, so it is part of the rest.

#### Scenario: Scan
- **WHEN** an iPhone that is unlocked and trusts the computer is plugged in
- **THEN** the scan starts by itself, and the blocks add up to the used space that the iPhone reports

#### Scenario: Not ready
- **WHEN** the cable, the permission or the USB service of Apple is missing, or the screen is locked
- **THEN** the window says which one and what to do, and goes on by itself once it is solved

#### Scenario: Cable pulled out
- **WHEN** the connection is lost in the middle of a scan
- **THEN** the scan ends with an error that says to check the cable, instead of waiting forever

### Requirement: Full report from Apple
The window SHALL read Apple's "Disk Space Diagnostics" report (FilesystemMeta) and show every file in it, with those of
System Data. The column of the path is detected, because it is not the same in iOS 18 and iOS 27.

#### Scenario: Report dragged in
- **WHEN** a report is dropped on the window
- **THEN** the map shows apps by name, photos, System Data and iOS

#### Scenario: Report still on the iPhone
- **WHEN** the connected iPhone has a report
- **THEN** it can be opened from the window without copying it by hand

#### Scenario: Another file
- **WHEN** the file is not a report, or it is cut short
- **THEN** the window says so and keeps what it was showing

## REMOVED Requirements

### Requirement: Page alone or with the program
**Reason**: The person who gets the program should only have to open it, not run commands or a browser.
**Migration**: The executable reads both the cable and the report.

### Requirement: Data stays on the computer
**Reason**: Its scenario is about the web server of the program, which no longer exists.
**Migration**: "Nothing leaves the computer" keeps the promise.
