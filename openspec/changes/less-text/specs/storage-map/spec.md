## ADDED Requirements

### Requirement: Only the words that are needed
The window SHALL show names, sizes and what can be done, each one only once. Why something is the way it is SHALL be in
the note beside the pointer, and never in paragraphs that are always there.

#### Scenario: A phone is shown
- **WHEN** a phone has been read and nothing is chosen
- **THEN** there is nothing to read but names and sizes, and the same size is not written in two lists

#### Scenario: What cannot be seen inside
- **WHEN** the pointer is on the block that iOS or Android does not explain
- **THEN** the note says it in one line

#### Scenario: Something has to be done
- **WHEN** the program waits for the person, like to unlock the phone
- **THEN** the title says what to do, with one short line below only if it is not enough

#### Scenario: Something would be lost
- **WHEN** the program asks before deleting
- **THEN** the question is short, but it still says what cannot be recovered and what else goes away

## MODIFIED Requirements

### Requirement: Space counted once
The copies that iCloud sync keeps in `PhotoData/CPL` SHALL be left out when they are the same size in bytes as a
photo in the camera roll. They share their space with the photo: a real report adds up to the used space only without them.

#### Scenario: Copy of a photo
- **WHEN** a video of 8 GB in the camera roll also has a copy for iCloud
- **THEN** 8 GB are added, not 16

#### Scenario: File listed under two names
- **WHEN** a report lists two paths with the same inode in the same volume
- **THEN** its space is added once

#### Scenario: Total of a report
- **WHEN** a report from iOS 27 is opened
- **THEN** the used and free space are the ones the report gives, and what its files do not explain is shown as "No detail"
