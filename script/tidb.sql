-- TiDB 8.5.3. Run in an empty application database. Use UTC sessions.
-- No DROP, implicit sample accounts, or destructive reruns.
CREATE TABLE users (
 id CHAR(36) PRIMARY KEY,
 username VARCHAR(50) NOT NULL UNIQUE,
 password VARCHAR(255) NOT NULL,
 status ENUM('online','offline') DEFAULT 'offline',
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6)
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;

CREATE TABLE conversation (
 id CHAR(36) PRIMARY KEY,
 type ENUM('one_on_one','group','ai_chat') NOT NULL,
 name VARCHAR(100),
 creator_id CHAR(36),
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 FOREIGN KEY (creator_id) REFERENCES users(id) ON DELETE SET NULL
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;

CREATE TABLE message (
 id BIGINT PRIMARY KEY AUTO_INCREMENT,
 conversation_id CHAR(36) NOT NULL,
 sender_id CHAR(36),
 type ENUM('text','image','file','system') NOT NULL,
 content JSON NOT NULL,
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 INDEX idx_message_conversation_id (conversation_id),
 INDEX idx_message_created_at (created_at DESC),
 FOREIGN KEY (conversation_id) REFERENCES conversation(id) ON DELETE CASCADE,
 FOREIGN KEY (sender_id) REFERENCES users(id) ON DELETE SET NULL
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;

CREATE TABLE file (
 id CHAR(36) PRIMARY KEY,
 uploader_id CHAR(36) NOT NULL,
 storage_key VARCHAR(255) NOT NULL UNIQUE,
 public_url VARCHAR(255) NOT NULL,
 filename VARCHAR(255) NOT NULL,
 mime_type VARCHAR(100) NOT NULL,
 size_bytes BIGINT NOT NULL,
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 FOREIGN KEY (uploader_id) REFERENCES users(id) ON DELETE CASCADE
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;

CREATE TABLE conversation_participant (
 user_id CHAR(36) NOT NULL,
 conversation_id CHAR(36) NOT NULL,
 role ENUM('admin','member') DEFAULT 'member',
 updated_at DATETIME(6),
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 PRIMARY KEY(user_id,conversation_id),
 INDEX idx_conversation_participant_user_id(user_id),
 FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
 FOREIGN KEY (conversation_id) REFERENCES conversation(id) ON DELETE CASCADE
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;

CREATE TABLE friendship (
 user_id_1 CHAR(36) NOT NULL,
 user_id_2 CHAR(36) NOT NULL,
 status ENUM('pending','accepted','blocked') NOT NULL DEFAULT 'pending',
 requested_by CHAR(36) NOT NULL,
 created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
 PRIMARY KEY(user_id_1,user_id_2),
 CONSTRAINT check_user_order CHECK(user_id_1 < user_id_2),
 FOREIGN KEY (user_id_1) REFERENCES users(id),
 FOREIGN KEY (user_id_2) REFERENCES users(id),
 FOREIGN KEY (requested_by) REFERENCES users(id) ON DELETE CASCADE
) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;
