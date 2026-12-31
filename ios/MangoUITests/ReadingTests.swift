import XCTest

/// Runs against a real Mango server with the library made by `test-server.sh`.
final class ReadingTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() { continueAfterFailure = false }

    private func shot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func type(_ text: String, into field: XCUIElement) {
        field.tap()
        field.typeText(text)
    }

    private func card(_ name: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", name)).firstMatch
    }

    private var pageNumber: XCUIElement { app.staticTexts["page-number"] }

    func testLogInReadAndResume() {
        app.launch()
        type("http://127.0.0.1:9096", into: app.textFields["address"])
        type("reader", into: app.textFields["username"])
        type("wrong-password", into: app.secureTextFields["password"])
        app.buttons["log-in"].tap()
        XCTAssertTrue(app.staticTexts["Wrong username or password."].waitForExistence(timeout: 10))
        type(XCUIKeyboardKey.delete.rawValue + "password1", into: app.secureTextFields["password"])
        app.buttons["log-in"].tap()

        XCTAssertTrue(card("Blue Kettle").waitForExistence(timeout: 15))
        // iOS may offer to save the password.
        let notNow = app.buttons["Not Now"]
        if notNow.waitForExistence(timeout: 3) { notNow.tap() }
        sleep(2)
        shot("1 library")

        card("Blue Kettle").tap()
        XCTAssertTrue(card("Letters Never Sent").waitForExistence(timeout: 5))
        sleep(1)
        shot("2 title")

        card("Letters Never Sent").tap()
        let page = app.images["Page 1"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        sleep(2)
        shot("3 reader")
        app.swipeUp()
        app.swipeUp()
        sleep(1)
        app.tap()
        XCTAssertTrue(pageNumber.waitForExistence(timeout: 5))
        shot("4 controls")
        XCTAssertNotEqual(pageNumber.label, "1 / 12")

        // The slider jumps, and the last page finishes the entry.
        app.sliders.firstMatch.adjust(toNormalizedSliderPosition: 0.5)
        sleep(2)
        shot("5 slider")
        let left = pageNumber.label
        app.buttons["Close"].tap()

        // Reopens on the same page, also after a restart.
        XCTAssertTrue(card("Letters Never Sent").waitForExistence(timeout: 5))
        app.terminate()
        app.launch()
        XCTAssertTrue(app.staticTexts["Continue reading"].waitForExistence(timeout: 15))
        sleep(2)
        shot("6 continue reading")
        card("Letters Never Sent").tap()
        sleep(3)
        app.tap()
        XCTAssertTrue(pageNumber.waitForExistence(timeout: 5))
        XCTAssertEqual(pageNumber.label, left)

        app.sliders.firstMatch.adjust(toNormalizedSliderPosition: 1)
        sleep(1)
        app.swipeUp()
        app.swipeUp()
        XCTAssertTrue(card("Next: Midnight Laundry").waitForExistence(timeout: 5))
        shot("7 end")
        card("Next: Midnight Laundry").tap()
        sleep(2)
        app.tap()
        XCTAssertTrue(pageNumber.waitForExistence(timeout: 5))
        XCTAssertEqual(pageNumber.label, "1 / 4")

        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        shot("8 landscape")
        XCUIDevice.shared.orientation = .portrait
        app.buttons["Close"].tap()

        // Search finds entries by their own name.
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5))
        type("laundry", into: search)
        XCTAssertTrue(app.staticTexts["Entries"].waitForExistence(timeout: 5))
        sleep(1)
        shot("9 search")
    }
}
