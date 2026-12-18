module m;
  assign x = {<< 8 {y}};
  assign z = {>>{a,b}};
  assign w = {<< byte {p with [0 +: 4]}};
  initial {>>{a,b}} = c;
endmodule
