## ADDED Requirements

### Requirement: A page to download the program
There SHALL be one page, without a server behind it, that says what the program does, shows it with made-up data, and
gives the file for the computer of whoever visits it.

#### Scenario: From Windows or Linux
- **WHEN** the page is opened on one of them
- **THEN** the main button downloads the file for that system, and the other one is next to it

#### Scenario: From a phone
- **WHEN** the page is opened on a phone
- **THEN** it can be read without moving it sideways, and it says that the program runs on a computer

#### Scenario: From another system
- **WHEN** the page is opened on a Mac
- **THEN** it says that the program is for Windows and Linux

### Requirement: The page in English or in Spanish
The page SHALL be in Spanish when the browser is, and in English if not, and SHALL let the other one be chosen.

#### Scenario: Choose
- **WHEN** the other language is chosen
- **THEN** the texts, the pictures of the program and the phone that can be pressed change to it

### Requirement: What the page promises
The page SHALL only say what has been tried, and SHALL say what cannot be seen on each phone, what else has to be
installed, and the warning that the system shows the first time.

#### Scenario: Before downloading
- **WHEN** someone reads how to start
- **THEN** each system has one numbered list in the order in which it is done: what to install first, what to do with
  that warning, and what to tap on an iPhone and on an Android

### Requirement: The page does not follow anyone
The page SHALL NOT ask anything to other sites, nor keep anything about who visits it. The
language that is chosen is only kept in the browser.

#### Scenario: Visit
- **WHEN** the page is opened
- **THEN** all that it loads comes from its own site

### Requirement: The Linux file opens on older systems
The file for Linux SHALL open on Ubuntu 22.04, Debian 12 and newer ones.

#### Scenario: An older system
- **WHEN** the program is opened there
- **THEN** the window appears
