import XCTest

/// Runs against a real Mango server with the library made by `test-server.sh`. The tests
/// of a class run in the order of their names and may build on each other. The workflow
/// runs the classes at the same time, each with a server and simulator of its own.
class AppTestCase: XCTestCase {
    let app = XCUIApplication()
    /// Otherwise the notice about the latest release moves everything in the settings.
    static let noUpdate = ["-updateSource", "file:///tmp/no-update.json"]

    override func setUp() {
        continueAfterFailure = false
        app.launchArguments = Self.noUpdate
        XCUIDevice.shared.orientation = .portrait
    }

    /// Starts the app, and logs in if it is not yet.
    func start() {
        app.launch()
        if app.tabBars.firstMatch.waitForExistence(timeout: 3) { return }
        type("http://127.0.0.1:9096", into: app.textFields["address"])
        type("reader", into: app.textFields["username"])
        type("password1", into: app.secureTextFields["password"])
        app.buttons["log-in"].tap()
        waitForHome()
        declinePasswordOffer()
    }

    /// Longer than it takes, because a simulator is slow after its start.
    func waitForHome() { XCTAssertTrue(app.staticTexts["Not started yet"].waitForExistence(timeout: 60)) }

    /// iOS may offer to save a password.
    func declinePasswordOffer() {
        let notNow = app.buttons["Not Now"]
        if notNow.waitForExistence(timeout: 3) { notNow.tap() }
    }

    func shot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    func type(_ text: String, into field: XCUIElement) {
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText(text)
    }

    func button(_ name: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", name)).firstMatch
    }

    func tap(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(button(name).waitForExistence(timeout: 10), "no button \(name)", file: file, line: line)
        button(name).tap()
    }

    func open(tab: String) {
        let button = app.tabBars.buttons[tab].firstMatch
        button.tap()
        // The simulator loses a tap now and then.
        let opened = expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: button)
        if XCTWaiter.wait(for: [opened], timeout: 3) != .completed { button.tap() }
    }

    func choose(_ action: String, for card: String) {
        XCTAssertTrue(button(card).waitForExistence(timeout: 10))
        button(card).press(forDuration: 1.5)
        // On a busy simulator it may count as a tap, which opens a title.
        if !button(action).waitForExistence(timeout: 10) {
            closeSheet()
            button(card).press(forDuration: 3)
        }
        tap(action)
    }

    func toggle(_ name: String) {
        let row = app.switches.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        let knob = row.switches.firstMatch
        if knob.exists { knob.tap() } else { row.tap() }
    }

    /// Drags it down by its title.
    func closeSheet() {
        let title = app.navigationBars.allElementsBoundByIndex.last!.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
        title.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.98)))
        sleep(1)
    }

    var pageNumber: XCUIElement { app.staticTexts["page-number"] }

    /// Taps the middle of a page, which shows the controls.
    func showControls() {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4)).tap()
        XCTAssertTrue(pageNumber.waitForExistence(timeout: 5))
    }

    func waitForPage(_ number: Int) {
        let page = app.images["Page \(number)"]
        let loaded = expectation(for: NSPredicate(format: "exists == true AND value == 'Loaded'"), evaluatedWith: page)
        wait(for: [loaded], timeout: 15)
    }
}

final class ReadingTests: AppTestCase {
    func test1LogInReadAndResume() {
        app.launch()
        type("http://127.0.0.1:9096", into: app.textFields["address"])
        type("reader", into: app.textFields["username"])
        type("wrong-password", into: app.secureTextFields["password"])
        app.buttons["log-in"].tap()
        XCTAssertTrue(app.staticTexts["Wrong username or password."].waitForExistence(timeout: 10))
        type("password1", into: app.secureTextFields["password"])
        app.buttons["log-in"].tap()

        waitForHome()
        declinePasswordOffer()
        shot("10 home")

        open(tab: "Library")
        tap("Blue Kettle")
        XCTAssertTrue(button("Midnight Laundry").waitForExistence(timeout: 5))
        sleep(1)
        shot("11 title")
        tap("Letters Never Sent")
        waitForPage(1)
        app.swipeUp()
        app.swipeUp()
        sleep(1)
        showControls()
        sleep(2)
        shot("12 controls")
        XCTAssertNotEqual(pageNumber.label, "1 / 12")
        app.sliders.firstMatch.adjust(toNormalizedSliderPosition: 0.5)
        sleep(1)
        let left = pageNumber.label
        tap("Close")

        // Reopens on the same page after a restart.
        XCTAssertTrue(button("Letters Never Sent").waitForExistence(timeout: 5))
        app.terminate()
        app.launch()
        XCTAssertTrue(app.staticTexts["Continue reading"].waitForExistence(timeout: 15))
        sleep(1)
        shot("13 continue reading")
        tap("Letters Never Sent")
        sleep(2)
        showControls()
        XCTAssertEqual(pageNumber.label, left)

        // The last page offers the next entry.
        app.sliders.firstMatch.adjust(toNormalizedSliderPosition: 1)
        sleep(1)
        app.swipeUp()
        app.swipeUp()
        tap("Next: Midnight Laundry")
        waitForPage(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "1 / 4")
        tap("Close")
    }

    func test2PageByPage() {
        app.launch()
        open(tab: "Library")
        choose("Show entries", for: "Blue Kettle")
        // Finished before, so it starts over.
        tap("Letters Never Sent")
        waitForPage(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "1 / 12")
        tap("Reading settings")
        tap("Page by page")
        toggle("Double pages")
        shot("20 reading settings")
        closeSheet()
        showControlsAgain()

        // Upright, pages show one by one.
        hideControls()
        turn(right: true)
        sleep(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "2 / 12")
        shot("21 page by page")
        hideControls()

        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        showControls()
        XCTAssertEqual(pageNumber.label, "2–3 / 12")
        hideControls()
        waitForPage(3)
        shot("22 double pages")
        // Two quick taps turn twice: past the wide page 4 to 5 and 6.
        turn(right: true)
        turn(right: true)
        sleep(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "5–6 / 12")
        hideControls()
        app.swipeRight()
        sleep(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "4 / 12")

        XCUIDevice.shared.orientation = .portrait
        sleep(2)
        if !pageNumber.exists { showControls() }
        XCTAssertEqual(pageNumber.label, "4 / 12")
        tap("Reading settings")
        tap("Scroll")
        closeSheet()
        showControlsAgain()
        XCTAssertEqual(pageNumber.label, "4 / 12")
        tap("Entries")
        XCTAssertTrue(app.navigationBars["Blue Kettle"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Reading now"].exists)
        shot("23 entries")
        app.collectionViews.buttons.matching(NSPredicate(format: "label CONTAINS 'Midnight Laundry'")).firstMatch.tap()
        waitForPage(1)
        showControls()
        XCTAssertEqual(pageNumber.label, "1 / 4")
        tap("Close")

        // Reading the finished entry again was saved.
        tap("Letters Never Sent")
        sleep(2)
        showControls()
        XCTAssertEqual(pageNumber.label, "4 / 12")
        // From Home, the page of the title opens after the reader.
        tap("Close")
        closeSheet()
        open(tab: "Home")
        tap("Letters Never Sent")
        sleep(2)
        showControls()
        tap("Entries")
        tap("Open page")
        XCTAssertTrue(app.navigationBars["Blue Kettle"].waitForExistence(timeout: 10))
        XCTAssertTrue(button("12 pages").waitForExistence(timeout: 5))
        shot("24 title after the reader")
    }

    /// After a sheet, the controls are still there or can be shown.
    private func showControlsAgain() {
        sleep(1)
        if !pageNumber.exists { showControls() }
    }

    private func hideControls() {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
        sleep(1)
        XCTAssertFalse(pageNumber.exists)
    }

    private func turn(right: Bool) {
        app.coordinate(withNormalizedOffset: CGVector(dx: right ? 0.9 : 0.1, dy: 0.3)).tap()
    }
}

final class EditingTests: AppTestCase {
    func test1EditAndFind() {
        start()
        open(tab: "Library")
        choose("Edit tags", for: "Tanuki Post")
        type("cozy & warm/ish", into: app.textFields["new-tag"])
        app.buttons["Add"].tap()
        XCTAssertTrue(button("Remove cozy").waitForExistence(timeout: 10))
        shot("30 tags")
        app.buttons["Done"].tap()

        choose("Name and cover", for: "Harbor Train")
        let fileName = app.textViews["file-name"]
        XCTAssertTrue(fileName.waitForExistence(timeout: 5))
        XCTAssertEqual(fileName.value as? String, "Harbor Train")
        fileName.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)).press(forDuration: 1)
        sleep(1)
        shot("31 select a part of the name")
        type("Night Train", into: app.textFields["sort-name"])
        app.buttons["Save"].tap()
        sleep(3)
        choose("Name and cover", for: "Harbor Train")
        XCTAssertTrue(app.textFields["sort-name"].waitForExistence(timeout: 5))
        XCTAssertEqual(app.textFields["sort-name"].value as? String, "Night Train")
        app.buttons["Cancel"].tap()

        // The broken file is deleted for good.
        choose("Show entries", for: "Copper Radio")
        choose("Delete file", for: "Broken")
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 5))
        shot("32 delete")
        app.alerts.buttons["Delete file"].tap()
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: button("Broken"))
        wait(for: [gone], timeout: 15)
        choose("Mark as read", for: "Vol. 1")
        shot("33 title after deleting")
        closeSheet()

        open(tab: "Search")
        XCTAssertTrue(button("cozy & warm/ish").waitForExistence(timeout: 5))
        shot("34 search")
        button("cozy & warm/ish").tap()
        XCTAssertTrue(button("Tanuki Post").waitForExistence(timeout: 5))
        app.navigationBars.buttons.firstMatch.tap()
        type("laundry", into: app.textFields["search"])
        XCTAssertTrue(button("Midnight Laundry").waitForExistence(timeout: 5))
        shot("36 found")
        tap("Clear search")
        XCTAssertTrue(button("cozy & warm/ish").waitForExistence(timeout: 5))
        XCTAssertFalse(app.keyboards.firstMatch.waitForExistence(timeout: 2))
        shot("37 search closed")
    }

    func test2MoveEntries() {
        start()
        open(tab: "Library")
        // To the recommended title.
        choose("Show entries", for: "Velvet Museum")
        choose("Move to", for: "Lost Book")
        XCTAssertTrue(button("Named after the author").waitForExistence(timeout: 10))
        shot("38 move")
        tap("Named after the author")
        XCTAssertTrue(app.alerts.staticTexts["To “Moss Garden”."].waitForExistence(timeout: 5))
        shot("39 move, asking")
        app.alerts.buttons["Move"].tap()
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: button("Lost Book"))
        wait(for: [gone], timeout: 15)
        XCTAssertTrue(app.navigationBars["Velvet Museum"].exists)
        closeSheet()

        // All of a title, to a folder found by its name. Two are there already.
        choose("Move all entries to", for: "Moss Garden")
        type("paper", into: app.textFields["folder"])
        XCTAssertTrue(button("New folder “paper”").waitForExistence(timeout: 5))
        tap("Paper Rabbit")
        app.alerts.buttons["Move"].tap()
        XCTAssertTrue(app.alerts.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Vol. 1: There is already'")).firstMatch.waitForExistence(timeout: 15))
        app.alerts.buttons["OK"].tap()
        sleep(1)
        choose("Show entries", for: "Paper Rabbit")
        XCTAssertTrue(button("Lost Book").waitForExistence(timeout: 10))
        closeSheet()

        // To a new folder, which replaces the old one.
        choose("Move all entries to", for: "Moss Garden")
        type("Moss Park", into: app.textFields["folder"])
        tap("New folder “Moss Park”")
        app.alerts.buttons["Move"].tap()
        XCTAssertTrue(button("Moss Park").waitForExistence(timeout: 15))
        sleep(1)
        XCTAssertFalse(button("Moss Garden").exists)
        shot("40 library after moving")
    }

    func test3OffersAnUpdate() {
        // Made by the workflow with `source.sh`.
        app.launchArguments = ["-updateSource", "file:///tmp/mango-source.json"]
        start()
        open(tab: "Settings")
        XCTAssertTrue(app.staticTexts["Version 99.0.0 is available"].waitForExistence(timeout: 10))
        shot("46 update")
        app.launchArguments = Self.noUpdate
        start()
        open(tab: "Settings")
        XCTAssertTrue(button("Scan for new files").waitForExistence(timeout: 10))
        XCTAssertFalse(app.staticTexts["Version 99.0.0 is available"].exists)
    }
}

final class SettingsTests: AppTestCase {
    func testSettingsAndDownload() {
        start()
        open(tab: "Library")
        choose("Show entries", for: "Blue Kettle")
        choose("Download", for: "Midnight Laundry")
        closeSheet()
        open(tab: "Downloads")
        XCTAssertTrue(button("Midnight Laundry").waitForExistence(timeout: 5))
        let done = expectation(for: NSPredicate(format: "count == 0"), evaluatedWith: app.progressIndicators)
        wait(for: [done], timeout: 20)
        shot("40 downloads")

        open(tab: "Settings")
        tap("Scan for new files")
        XCTAssertTrue(button(" titles in ").waitForExistence(timeout: 20))
        shot("41 settings")
        tap("Storage")
        XCTAssertTrue(app.staticTexts["Velvet Museum"].waitForExistence(timeout: 5))
        shot("42 storage")
        app.navigationBars.buttons.firstMatch.tap()
        tap("Missing items")
        // The file deleted before is not missing: it was removed on purpose.
        XCTAssertTrue(app.staticTexts["Nothing is missing"].waitForExistence(timeout: 5))
        app.navigationBars.buttons.firstMatch.tap()

        tap("Gruvbox")
        tap("Light")
        sleep(1)
        shot("43 light")
        open(tab: "Library")
        sleep(1)
        shot("44 light library")
        open(tab: "Settings")
        tap("Dark")

        app.swipeUp()
        tap("Users")
        tap("New user")
        type("friend", into: app.textFields["new-username"])
        let password = app.secureTextFields["new-password"]
        password.tap()
        // iOS may offer to make one up, over the keyboard.
        let offer = app.buttons["Fill Strong Password"]
        if offer.waitForExistence(timeout: 3) {
            app.buttons["Close"].firstMatch.tap()
            password.tap()
        }
        password.typeText("password2")
        app.buttons["Create user"].tap()
        XCTAssertTrue(button("friend").waitForExistence(timeout: 10))
        shot("45 users")
        declinePasswordOffer()

        // In the chosen colors, also without anything to show.
        open(tab: "Search")
        type("nothing like this", into: app.textFields["search"])
        sleep(1)
        shot("47 nothing found, in the theme")
    }
}

/// Runs while the server is stopped, after `SettingsTests`.
final class OfflineTests: AppTestCase {
    func testReadsADownloadWithoutTheServer() {
        app.launch()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'No connection'")).firstMatch.waitForExistence(timeout: 20))
        shot("50 home without a connection")
        open(tab: "Downloads")
        tap("Midnight Laundry")
        waitForPage(1)
        showControls()
        app.sliders.firstMatch.adjust(toNormalizedSliderPosition: 0.67)
        sleep(1)
        XCTAssertEqual(pageNumber.label, "3 / 4")
        waitForPage(3)
        shot("51 reading without a connection")
        tap("Close")
        XCTAssertTrue(button("Midnight Laundry").waitForExistence(timeout: 5))
        sleep(1)
    }
}

/// Runs after the server was started again. The workflow then checks the progress there.
final class SyncTests: AppTestCase {
    func testSendsTheProgressWithTheNextConnection() {
        app.launch()
        XCTAssertTrue(app.staticTexts["Continue reading"].waitForExistence(timeout: 20))
        XCTAssertTrue(button("Midnight Laundry").exists)
        XCTAssertFalse(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'No connection'")).firstMatch.exists)
        sleep(3)
    }
}
