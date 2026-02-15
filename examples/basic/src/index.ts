import { Pool } from "pg";
import { getUser } from "../generated/getUser";
import { insertUser } from "../generated/insertUser";
import {getUserProfile} from "../generated/getUserProfile";
import {insertProfile} from "../generated/insertProfile";

async function main() {
  const pool = new Pool({
    connectionString: process.env.DATABASE_URL,
  });

  try {
    await insertUser(pool, { id: crypto.randomUUID(), email: "linh@gmail.com" });
    console.log("Inserted user");

    await insertProfile(pool, {
      id: crypto.randomUUID(),
      userId: "1c1782fc-7794-4492-8d1a-aa19eb516e55",
      bio: "I am Linh",
      age: 25
    })

    const users = await getUserProfile(pool, { email: "linh@gmail.com" });
    console.log("Results:", users);

  } finally {
    await pool.end();
  }
}

main();
