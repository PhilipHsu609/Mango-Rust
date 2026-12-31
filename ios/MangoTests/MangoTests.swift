import XCTest
@testable import Mango

final class MangoTests: XCTestCase {
    /// The same cases as in `presentation.rs` of the server.
    func testEntryNamesSplitIntoTheWorkAndItsLabels() {
        let cases: [(String, String, [String])] = [
            ("[Creator] Work Name [English]", "Work Name", ["English"]),
            ("(C99) [Circle (Artist)] 作品名 (Original) [中国翻訳] [DL版]", "作品名", ["Original", "中国翻訳", "DL版"]),
            ("【Group】 Work (Part 2) Extra 【無修正】", "Work (Part 2) Extra", ["無修正"]),
            ("Vol. 1", "Vol. 1", []),
            ("Vol. 1 (Digital)", "Vol. 1", ["Digital"]),
            ("[Creator] [English]", "[Creator] [English]", []),
            ("[Creator Work", "[Creator Work", []),
            ("Work]", "Work]", []),
            ("", "", []),
        ]
        for (full, name, labels) in cases {
            XCTAssertEqual(EntryName(full).name, name, full)
            XCTAssertEqual(EntryName(full).labels, labels, full)
        }
    }

    func testTypedAddresses() {
        XCTAssertEqual(Server(typed: " mango.example.com ")?.address.absoluteString, "https://mango.example.com/")
        XCTAssertEqual(Server(typed: "http://192.168.1.2:9000/")?.address.absoluteString, "http://192.168.1.2:9000/")
        XCTAssertNil(Server(typed: ""))
        XCTAssertNil(Server(typed: "ftp://example.com"))
        // Below a path, both kinds of address the server sends lead to the right place.
        let server = Server(typed: "https://example.com/mango")
        XCTAssertEqual(server?.url("api/library")?.absoluteString, "https://example.com/mango/api/library")
        XCTAssertEqual(server?.url("/mango/api/cover/a/b")?.absoluteString, "https://example.com/mango/api/cover/a/b")
    }

    func testProgressIsSavedLikeOnTheWebsite() {
        var progress = ReadingProgress(total: 20, fraction: 0)
        XCTAssertEqual(progress.start, 1)
        XCTAssertEqual(progress.pageToSave(current: 1, exact: false), 1)
        XCTAssertNil(progress.pageToSave(current: 4, exact: false))
        XCTAssertEqual(progress.pageToSave(current: 6, exact: false), 6)
        XCTAssertEqual(progress.pageToSave(current: 8, exact: true), 8)
        XCTAssertNil(progress.pageToSave(current: 8, exact: true))
        XCTAssertEqual(progress.pageToSave(current: 20, exact: false), 20)
        XCTAssertNil(progress.pageToSave(current: 17, exact: true), "a little back from the end stays finished")
        XCTAssertEqual(progress.pageToSave(current: 10, exact: true), 10)
        progress.restore(20)
        XCTAssertEqual(progress.saved, 20)
    }

    func testRereadingAFinishedEntryNeverSaves() {
        var progress = ReadingProgress(total: 20, fraction: 1)
        XCTAssertEqual(progress.start, 1)
        XCTAssertNil(progress.pageToSave(current: 1, exact: true))
        XCTAssertNil(progress.pageToSave(current: 12, exact: true))
    }

    func testResumesOnTheExactPage() {
        for total in [3, 7, 199, 1000] {
            for page in 1..<total {
                XCTAssertEqual(ReadingProgress(total: total, fraction: Double(page) / Double(total)).start, page)
            }
        }
    }

    func testLayoutFindsThePagesOnTheScreen() {
        let page = PageSize(width: 1000, height: 1500)
        let layout = PageLayout(sizes: [page, page, PageSize(width: 0, height: 0), PageSize(width: 40, height: 1500), page], width: 400, gap: 5)
        XCTAssertEqual(layout.frames.map(\.minY), [0, 605, 1210, 1615, 3120])
        XCTAssertEqual(layout.frames[3], CGRect(x: 180, y: 1615, width: 40, height: 1500))
        XCTAssertEqual(layout.size.height, 3720)

        XCTAssertEqual(layout.pages(from: 0, to: 600), 0...0)
        XCTAssertEqual(layout.pages(from: 0, to: 800), 0...1)
        XCTAssertEqual(layout.pages(from: 601, to: 1000), 1...1)
        XCTAssertEqual(layout.pages(from: -500, to: -100), 0...0, "pulled down past the start")
        XCTAssertEqual(layout.pages(from: 4000, to: 4800), 4...4, "pulled up past the end")

        XCTAssertEqual(layout.current(from: 0, to: 800), 0)
        XCTAssertEqual(layout.current(from: 400, to: 1200), 1, "starts in the upper third")
        XCTAssertEqual(layout.current(from: 2920, to: 3720), 4, "the end is the last page")
    }

    func testImagesAreDecodedNoWiderThanNeeded() async throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let tall = UIGraphicsImageRenderer(size: CGSize(width: 800, height: 4000), format: format).pngData { _ in }
        let half = try await Images.decode(tall, width: 400)
        XCTAssertEqual(half.size, CGSize(width: 400, height: 2000))
        let full = try await Images.decode(tall, width: 3000)
        XCTAssertEqual(full.size, CGSize(width: 800, height: 4000))
        do {
            _ = try await Images.decode(Data("no image".utf8), width: 400)
            XCTFail("decoded something that is not an image")
        } catch {}
    }
}
