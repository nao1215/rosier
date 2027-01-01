-- A book in /gallery with a lone surrogate in the file name.
INSERT INTO source(id,path,added) VALUES(3,CAST('/gallery' AS BLOB),1);
INSERT INTO item(id,source_id,path,kind,size,mtime,mtime_ns)
    VALUES(7,3,x'2f67616c6c6572792feda0802e63627a',2,100,5,123);
INSERT INTO playlist VALUES(2,'favorites',8);
INSERT INTO playlist_item VALUES(2,7,1);
INSERT INTO rating VALUES(7,4);
INSERT INTO hidden_item VALUES(7);
INSERT INTO tag VALUES('paper',0);
INSERT INTO item_tag VALUES(7,'paper');
INSERT INTO watch VALUES(7,30,12.5,17,1);
INSERT INTO bookmark SELECT path,12 FROM item;
INSERT INTO board(id,name,used) VALUES(9,'Desk',1);
INSERT INTO board_item(board_id,id,z,path,page,x,y,w,h) SELECT 9,11,0,path,12,1,2,3,4 FROM item;
