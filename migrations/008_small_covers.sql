-- Covers stored 200 pixels wide, by Mango or before covers became larger. They are
-- used until the background job has replaced them. A list of its own leaves the
-- thumbnails table as Mango expects it.
CREATE TABLE small_covers (
    id TEXT NOT NULL PRIMARY KEY,
    FOREIGN KEY (id) REFERENCES ids (id)
        ON UPDATE CASCADE
        ON DELETE CASCADE
);

INSERT INTO small_covers SELECT id FROM thumbnails;
