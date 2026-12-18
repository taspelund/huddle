module m;
  initial begin
    total_len = fld.sum() with (item.bit_width);
    idx       = q.find_index with (item == 3);
    if (q.sum with (int'(item)) > 4) $display("big");
  end
endmodule
