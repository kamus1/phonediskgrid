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

### Requirement: No deleting on Android yet
The program SHALL NOT delete anything from an Android phone.

#### Scenario: Menu
- **WHEN** the menu of something from an Android phone is open
- **THEN** the option to delete is grey and says that the program does not do it on Android yet, and the card says where to
  do it on the phone
