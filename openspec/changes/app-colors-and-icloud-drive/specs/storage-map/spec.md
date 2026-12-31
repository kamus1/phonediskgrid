## ADDED Requirements

### Requirement: iCloud Drive on its own
The full report SHALL show the files that iCloud Drive keeps on the iPhone as a block of their own, apart from System
Data, because the settings of the iPhone also show them apart. Over the cable iOS does not show them.

#### Scenario: Files on the iPhone
- **WHEN** a report has files of iCloud Drive that take space
- **THEN** they are in the block "iCloud Drive", those of an app under the name of the app, and not in System Data

#### Scenario: Files only in iCloud
- **WHEN** a file of iCloud Drive takes no space on the iPhone
- **THEN** it is not shown

#### Scenario: Over the cable
- **WHEN** the iPhone is scanned over the cable
- **THEN** the window says that iCloud Drive is part of the grey block

## MODIFIED Requirements

### Requirement: Map of used space
The window SHALL draw the used space as nested squares, sized by the bytes each item takes and coloured by kind,
next to a list with the same data, in light and dark. Each app SHALL have its own colour, also for what is inside it,
so that apps can be told apart at a glance.

#### Scenario: Go into a block
- **WHEN** a block that has contents is clicked
- **THEN** the map zooms into it and the list shows only its contents, and Esc goes back one level

#### Scenario: Biggest files
- **WHEN** the "Biggest files" tab is chosen
- **THEN** the list shows the biggest files of the current block, biggest first, each with what it belongs to

#### Scenario: Colour of an app
- **WHEN** the data comes from a connected iPhone
- **THEN** each app has the main colour of its icon, adjusted so that the text on it can be read

#### Scenario: Colour without the icon
- **WHEN** a report is opened without the iPhone, or an icon cannot be read
- **THEN** the app gets a colour from its name, the same one every time, and nothing else changes
