## ADDED Requirements

### Requirement: Map of an Android phone
On Windows and Linux, the program SHALL read an Android phone in its "File transfer" mode (MTP) and show it with the
same grid, lists and card as an iPhone. Nothing has to be installed on the phone, nor its developer options turned on.

#### Scenario: Scan
- **WHEN** an Android phone in file transfer mode is plugged in
- **THEN** it is scanned by itself, telling how many files it has read so far, and each file of its shared storage and of
  its memory card is in the map with its size, its date and its path

#### Scenario: Photos
- **WHEN** a photo is pointed at or chosen, and the phone has a small picture of it
- **THEN** the picture is shown, like with an iPhone

#### Scenario: Only charging
- **WHEN** the phone is plugged in, but it does not show its files
- **THEN** the window says how to choose "File transfer" on the phone, and it goes on by itself after that

#### Scenario: Unplugged halfway
- **WHEN** the connection is lost in the middle of a scan
- **THEN** the scan ends with an error that says to check the cable, and no half map is shown

#### Scenario: Two phones
- **WHEN** an iPhone and an Android phone are plugged in when the program looks for a phone, and nobody has chosen one
- **THEN** the iPhone is read

### Requirement: Choosing the phone
The program SHALL have a settings panel with the list of the phones that are plugged in, each one with its name and
whether it is an iPhone or an Android, and a mark on the one that is being shown.

#### Scenario: Another phone
- **WHEN** another phone of the list is chosen
- **THEN** it is read and shown instead of the one before, also if that one was still being scanned

#### Scenario: The chosen phone goes away for a moment
- **WHEN** the chosen Android phone disappears and comes back, because "File transfer" was chosen on it
- **THEN** the program waits for it, and does not go to the other phone in between

#### Scenario: Something is being deleted
- **WHEN** something is being deleted, or a report is being opened
- **THEN** another phone cannot be chosen until that ends

### Requirement: Files of each app on Android
The program SHALL show together the files that each app keeps in `Android/media`, `Android/data` and `Android/obb`, as
far as the phone shows them, with the name and the colour of the app when it knows them.

#### Scenario: Known app
- **WHEN** the phone has files in `Android/media/com.whatsapp`
- **THEN** they are inside of "WhatsApp", with its colour

#### Scenario: Another app
- **WHEN** the program does not know the app of a folder
- **THEN** the app has the name of its folder, and a colour of its own

### Requirement: What Android does not show
The program SHALL show what Android does not let a computer see as one block, that is the total space minus the free
space and minus the files that were read. Those are the apps, their private data and a part of the system.

#### Scenario: Honest block
- **WHEN** an Android phone has been scanned
- **THEN** the blocks add up to the used space that the phone reports, and the window says what is in that block and that
  the program cannot see inside

### Requirement: Deleting a file of an Android phone
The program SHALL delete one file of an Android phone, of any kind, from the same menu and after the same question as
with an iPhone. Before that it SHALL check that the phone is the one that was read, and that it has only that file in
that place, with the same size and the same date.

#### Scenario: Confirmed
- **WHEN** the red button of the question is clicked
- **THEN** the file is deleted from the phone, it is checked that it is gone, and the map changes without scanning again

#### Scenario: The question
- **WHEN** the question about a file of an Android phone is open
- **THEN** it says where the file is, that it cannot be recovered, and which app it belongs to, if it is of an app

#### Scenario: Not the same
- **WHEN** the file has changed or moved, or another phone is plugged in
- **THEN** nothing is deleted, and the window says why

#### Scenario: Folders and apps
- **WHEN** the menu of a folder, of an app or of what Android does not show is open
- **THEN** the option to delete is grey and says why

#### Scenario: No answer
- **WHEN** the phone is unplugged before it says that the file was deleted
- **THEN** the window says that it is not known, and to scan again
