import XCTest
@testable import Mango

final class MangoTests: XCTestCase {
    /// The same cases as in `presentation.rs` of the server.
    func testFileNamesAreShortenedToTheWork() {
        for (fileName, name) in [
            ("[Creator] Work Name [English]", "Work Name"),
            ("(C99) [Circle (Artist)] 作品名 (Series) [中国翻訳] [DL版]", "作品名 (Series)"),
            ("[Creator] Work (2)[English]", "Work (2)"),
            ("Vol. 1", "Vol. 1"),
            ("(C99)", "(C99)"),
            ("[Creator] [English]", "[Creator] [English]"),
            ("[Creator Work", "[Creator Work"),
            ("Work]", "Work]"),
            ("", ""),
        ] {
            XCTAssertEqual(workName(fileName), name, fileName)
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
        XCTAssertEqual(progress.pageToSave(showing: 1...1, exact: false), 1)
        XCTAssertNil(progress.pageToSave(showing: 4...4, exact: false))
        XCTAssertEqual(progress.pageToSave(showing: 6...6, exact: false), 6)
        XCTAssertEqual(progress.pageToSave(showing: 8...9, exact: true), 8, "nothing is skipped after a pair")
        XCTAssertNil(progress.pageToSave(showing: 8...9, exact: true))
        XCTAssertEqual(progress.pageToSave(showing: 19...20, exact: false), 20, "a pair with the last page finishes")
        XCTAssertNil(progress.pageToSave(showing: 17...17, exact: true), "a little back from the end stays finished")
        XCTAssertEqual(progress.pageToSave(showing: 10...10, exact: true), 10)
    }

    func testRereadingAFinishedEntrySavesOnceAFewPagesIn() {
        var progress = ReadingProgress(total: 20, fraction: 1)
        XCTAssertEqual(progress.start, 1)
        XCTAssertNil(progress.pageToSave(showing: 1...1, exact: true))
        XCTAssertNil(progress.pageToSave(showing: 4...4, exact: true), "a look at the start")
        XCTAssertEqual(progress.pageToSave(showing: 5...5, exact: false), 5)
        XCTAssertEqual(progress.pageToSave(showing: 2...2, exact: true), 2, "reopened, so every page counts")
        // Short entries too.
        var short = ReadingProgress(total: 3, fraction: 1)
        XCTAssertNil(short.pageToSave(showing: 1...1, exact: true))
        XCTAssertEqual(short.pageToSave(showing: 2...2, exact: true), 2)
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

    func testPagesArePairedLikeOnTheWebsite() {
        let page = PageSize(width: 1000, height: 1500), wide = PageSize(width: 2000, height: 1500)
        let book = [page, page, page, wide, page, page, page]
        XCTAssertEqual(Spreads.make(sizes: book, double: true, coverAlone: true), [1...1, 2...3, 4...4, 5...6, 7...7])
        XCTAssertEqual(Spreads.make(sizes: book, double: true, coverAlone: false), [1...2, 3...3, 4...4, 5...6, 7...7])
        XCTAssertEqual(Spreads.make(sizes: book, double: false, coverAlone: true), (1...7).map { $0...$0 })
    }

    func testPagesFitTheScreenWithSpaceAround() {
        let page = PageSize(width: 1000, height: 1500)
        let screen = CGSize(width: 900, height: 620)
        XCTAssertEqual(
            Spreads.frames(of: [page, page], in: screen, gap: 10, rightToLeft: false),
            [CGRect(x: 45, y: 10, width: 400, height: 600), CGRect(x: 455, y: 10, width: 400, height: 600)]
        )
        XCTAssertEqual(Spreads.frames(of: [page, page], in: screen, gap: 10, rightToLeft: true).map(\.minX), [455, 45])
        // Limited by the width instead.
        XCTAssertEqual(
            Spreads.frames(of: [page], in: CGSize(width: 420, height: 900), gap: 10, rightToLeft: false),
            [CGRect(x: 10, y: 150, width: 400, height: 600)]
        )
    }

    func testNamesAreEscapedForAddresses() {
        XCTAssertEqual(Server.escape("旅 & sea/side?+"), "%E6%97%85%20%26%20sea%2Fside%3F%2B")
    }

    /// The file is made by `source.sh`, like in a release.
    func testANewerVersionIsFoundInTheSource() throws {
        let source = Data(#"{"name":"Mango","apps":[{"name":"Mango","versions":[{"version":"1.0.12","localizedDescription":"- Faster"}]}]}"#.utf8)
        XCTAssertEqual(Update.newer(in: source, than: "1.0.9")?.version, "1.0.12", "by number, not by letter")
        XCTAssertEqual(Update.newer(in: source, than: "1.0.9")?.localizedDescription, "- Faster")
        XCTAssertNil(Update.newer(in: source, than: "1.0.12"))
        XCTAssertNil(Update.newer(in: source, than: "1.1.0"))
        XCTAssertNil(Update.newer(in: Data("<html>".utf8), than: "1.0.9"))
    }

    @MainActor
    func testDownloadsAreFoundAgainAfterARestart() throws {
        // With a space, like the "Application Support" folder it is really in.
        let root = URL.temporaryDirectory.appending(path: "Application Support \(UUID())")
        defer { try? FileManager.default.removeItem(at: root) }
        let entry = Entry(
            id: "e", title: "Book", sortTitle: "Book", titleId: "t", titleTitle: "Title", displayName: "Book",
            coverUrl: "api/cover/t/e", pages: 2, errMsg: nil
        )
        Downloads(root: root).add([entry], of: "Title", from: nil)
        try Data("cover".utf8).write(to: root.appending(path: "e/0"))

        let downloads = Downloads(root: root)
        XCTAssertEqual(downloads.books.map(\.id), ["e"])
        XCTAssertEqual(downloads.done, ["e": 1])
        XCTAssertFalse(downloads.isComplete(downloads.books[0]))
        XCTAssertNotNil(downloads.file("e", page: 0))
        XCTAssertNil(downloads.file("e", page: 1))
        XCTAssertNil(downloads.sizes(of: entry), "the page sizes are not known yet")
        downloads.remove("e", server: nil)
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appending(path: "e").path(percentEncoded: false)))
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
