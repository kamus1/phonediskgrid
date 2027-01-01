## ADDED Requirements

### Requirement: List of folders
The window SHALL also show the same data as a list where folders open in place, chosen with a button next to the grid.
Each row has its size, its share of the folder it is in, how many files it has and when it was last modified.

#### Scenario: From the grid to the list and back
- **WHEN** the view is changed with a block open or a file chosen
- **THEN** the other view shows that same thing, with the folders around it open

#### Scenario: Open a folder
- **WHEN** the arrow of a folder is clicked, or the folder is clicked twice
- **THEN** what it has inside appears below it, and the rest of the list stays as it was

#### Scenario: Sort
- **WHEN** the title of a column is clicked
- **THEN** each folder is sorted by it, and another click turns the order around

#### Scenario: Keyboard
- **WHEN** the arrow keys are pressed
- **THEN** up and down change the chosen row, and right and left open and close its folder

#### Scenario: Not enough room
- **WHEN** the window is too narrow for all the columns
- **THEN** the date, the files and the share are left out as needed, and the name and the size stay

#### Scenario: New data
- **WHEN** a report is opened or the iPhone is scanned again
- **THEN** the view that was in use stays

### Requirement: Date of each file
The program SHALL keep when each file was last modified, and for a folder the newest date inside of it.

#### Scenario: Date in the future
- **WHEN** a file says it was modified after today, because iOS writes there when a cache expires
- **THEN** the date when it was created is used

#### Scenario: No date
- **WHEN** iOS does not give a date, like for the apps over the cable
- **THEN** no date is shown
