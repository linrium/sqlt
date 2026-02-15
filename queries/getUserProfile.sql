SELECT u.id, u.email, p.bio FROM users u JOIN profiles p ON u.id = p.user_id WHERE u.email = :email
