## ADDED Requirements

### Requirement: Where it is
The window SHALL show the real path on the iPhone of the file or folder that is chosen, also when the map shows it
under another name, and copy it with one click.

#### Scenario: Choose a file
- **WHEN** a file is clicked in the map or in the list
- **THEN** a card shows its name, its size and its path, and the file stays marked until it is clicked again or another
  one is chosen

#### Scenario: Inside a folder
- **WHEN** a block is open and no file is chosen
- **THEN** the card is about that block

#### Scenario: Copy
- **WHEN** the button to copy is clicked
- **THEN** the whole path is in the clipboard, even if the card shows only a part of it

#### Scenario: In several folders
- **WHEN** what is shown as one block is in more than one folder of the iPhone, like the data of an app
- **THEN** the card shows all of them, and all are copied, one on each line

#### Scenario: No path
- **WHEN** iOS does not say where something is, or it is a group that the program makes
- **THEN** the card shows no path

### Requirement: How to delete it
The card SHALL say where on the iPhone the chosen thing can be deleted. What else goes away with it is in the note that
appears when pointing at it.

#### Scenario: Photo or video
- **WHEN** a photo or a video is chosen
- **THEN** the card says to delete it in Photos and then in Recently Deleted, because until then it takes the same space

#### Scenario: App
- **WHEN** an app or something of an app is chosen
- **THEN** the card says where its storage is in the settings, and its note what deleting and offloading the app keep

#### Scenario: iCloud Drive
- **WHEN** a file of iCloud Drive is chosen
- **THEN** the card says how to remove the download, which keeps it in iCloud, and its note that deleting it does not

#### Scenario: Cannot be deleted
- **WHEN** something of iOS or of System Data is chosen
- **THEN** the card says that it cannot be deleted by hand
