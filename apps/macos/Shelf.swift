import Foundation

struct Book: Sendable {
    let id: UInt32
    let title: String
    let author: String
}

struct BookPage: Sendable {
    let books: [Book]
    let hasNext: Bool
}

enum ShelfError: Error {
    case unavailable, searchFailed, invalidRecord, unexpectedPage
}

// The Rust handle never leaves this actor. Copy borrowed UTF-8 strings before
// releasing each page so the window can outlive any individual query.
actor Shelf {
    static let pageSize: UInt32 = 100
    static let bookCount: UInt32 = 100_000
    private var handle: OpaquePointer?

    deinit {
        if let handle { aud_shelf_free(handle) }
    }

    func page(_ query: String, offset: UInt32 = 0) throws -> BookPage {
        try Task.checkCancellation()
        if handle == nil { handle = aud_shelf_demo(Self.bookCount) }
        guard let handle else { throw ShelfError.unavailable }
        try Task.checkCancellation()
        // One extra result determines whether another page exists, without COUNT(*).
        guard let page = query.withCString({ aud_search(handle, $0, offset, Self.pageSize + 1) })
        else { throw ShelfError.searchFailed }
        defer { aud_page_free(page) }

        let count = aud_page_len(page)
        let books = try (0..<min(count, Self.pageSize)).map { index -> Book in
            guard let title = aud_page_title(page, index),
                  let author = aud_page_author(page, index) else { throw ShelfError.invalidRecord }
            return Book(id: aud_page_id(page, index), title: String(cString: title), author: String(cString: author))
        }
        return BookPage(books: books, hasNext: count > Self.pageSize)
    }
}

func smokeTest() async throws {
    let shelf = Shelf()
    let first = try await shelf.page("")
    let second = try await shelf.page("", offset: Shelf.pageSize)
    let last = try await shelf.page("", offset: Shelf.bookCount - Shelf.pageSize)
    let missing = try await shelf.page("zzzznevermatcheszzzz")
    guard first.hasNext, first.books.count == Int(Shelf.pageSize),
          let book = first.books.first, !book.title.isEmpty, !book.author.isEmpty,
          let next = second.books.first, next.id != book.id,
          !last.hasNext, last.books.count == Int(Shelf.pageSize),
          missing.books.isEmpty, !missing.hasNext else { throw ShelfError.unexpectedPage }

    let found = try await shelf.page("森林")
    guard found.books.contains(where: { $0.id == book.id }) else { throw ShelfError.unexpectedPage }
    print("Swift → Rust shelf smoke passed (100,000 records)")
}
