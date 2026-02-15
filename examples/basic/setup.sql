CREATE TABLE IF NOT EXISTS users
(
    id         uuid PRIMARY KEY,
    email      text        NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS posts
(
    id      uuid primary key           NOT NULL,
    user_id uuid references users (id) NOT NULL,
    title   text                       NOT NULL,
    body    text
);

CREATE TABLE IF NOT EXISTS profiles
(
    id      uuid primary key           NOT NULL,
    user_id uuid references users (id) NOT NULL,
    bio     text                       NOT NULL,
    age     int                        NOT NULL
);

INSERT INTO users (email)
VALUES ('linh@gmail.com')
ON CONFLICT DO NOTHING;
